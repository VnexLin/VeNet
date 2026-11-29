<script setup lang="ts">
// Subscriptions of the built-in kernel: add / update / switch / delete, rule
// edits, raw editing, and the global extension (Merge YAML + JS script).
import { computed, onMounted, onUnmounted, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NInput,
  NModal,
  NPopconfirm,
  NProgress,
  NRadio,
  NRadioGroup,
  NTabPane,
  NTabs,
  NTag,
  useMessage,
} from "naive-ui";
import { Eye, FileCode, ListFilter, RefreshCw } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import RuleEditor from "@/components/kernel/RuleEditor.vue";
import { useServiceStore } from "@/stores/service";
import { useTakeoverStore } from "@/stores/takeover";
import type { KernelExtension, KernelView, ProfileEntry } from "@/api/types";
import { errorMessage, formatBytes } from "@/utils/format";

const service = useServiceStore();
const takeover = useTakeoverStore();
const message = useMessage();

const view = ref<KernelView | null>(null);
const loadError = ref<string | null>(null);
const busy = ref<string | null>(null);
let timer: number | undefined;

async function load() {
  const c = service.client;
  if (!c) return;
  try {
    view.value = await c.kernel();
    loadError.value = null;
  } catch (e) {
    loadError.value = errorMessage(e);
  }
}

async function run<T>(key: string, fn: () => Promise<T>, ok: string): Promise<T | undefined> {
  busy.value = key;
  try {
    const r = await fn();
    message.success(ok);
    void takeover.refresh();
    return r;
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
    return undefined;
  } finally {
    busy.value = null;
  }
}

// ---------------------------------------------------------- subscriptions ----
const addName = ref("");
const addUrl = ref("");
const addText = ref("");
const pasteMode = ref(false);

async function addProfile() {
  const c = service.client;
  if (!c) return;
  const url = pasteMode.value ? null : addUrl.value.trim();
  const text = pasteMode.value ? addText.value : null;
  const v = await run("add", () => c.addProfile(addName.value.trim(), url, text), "已添加订阅");
  if (v) {
    view.value = v;
    addName.value = "";
    addUrl.value = "";
    addText.value = "";
  }
}

async function act(p: ProfileEntry, action: "update" | "activate" | "delete") {
  const c = service.client;
  if (!c) return;
  const text = { update: `已更新 ${p.name}`, activate: `已切换到 ${p.name}`, delete: `已删除 ${p.name}` }[action];
  const v = await run(`${action}:${p.id}`, () => c.profileAction(p.id, action), text);
  if (v) view.value = v;
}

function usagePercent(p: ProfileEntry): number | null {
  const u = p.usage;
  if (!u || !u.total) return null;
  return Math.min(100, Math.round(((u.upload + u.download) / u.total) * 100));
}

const editedCount = (p: ProfileEntry) =>
  (p.rules?.prepend.length ?? 0) + (p.rules?.append.length ?? 0) + (p.rules?.delete.length ?? 0);

// Rule editor
const ruleTarget = ref<ProfileEntry | null>(null);
function closeRules() {
  ruleTarget.value = null;
  void load();
}

// Raw editor
const rawTarget = ref<ProfileEntry | null>(null);
const rawText = ref("");
const rawLoading = ref(false);
async function openRaw(p: ProfileEntry) {
  const c = service.client;
  if (!c) return;
  rawTarget.value = p;
  rawLoading.value = true;
  try {
    rawText.value = await c.profileContent(p.id);
  } catch (e) {
    message.error(errorMessage(e));
    rawTarget.value = null;
  } finally {
    rawLoading.value = false;
  }
}
async function saveRaw() {
  const c = service.client;
  const p = rawTarget.value;
  if (!c || !p) return;
  const ok = await run("raw", () => c.setProfileContent(p.id, rawText.value), `已保存 ${p.name}`);
  if (ok !== undefined) {
    rawTarget.value = null;
    void load();
  }
}

// ------------------------------------------------------- global extension ----
const ext = ref<KernelExtension | null>(null);
const extSaved = ref<KernelExtension | null>(null);
const extTab = ref<"merge" | "script">("merge");
const extDirty = computed(
  () => !!ext.value && !!extSaved.value && (ext.value.merge !== extSaved.value.merge || ext.value.script !== extSaved.value.script),
);

async function loadExt() {
  const c = service.client;
  if (!c) return;
  try {
    const e = await c.extension();
    ext.value = { ...e };
    extSaved.value = { ...e };
  } catch (e) {
    message.error(errorMessage(e));
  }
}

async function saveExt() {
  const c = service.client;
  const e = ext.value;
  if (!c || !e) return;
  const r = await run("ext", () => c.setExtension(e), "全局扩展已保存并应用");
  if (r !== undefined) extSaved.value = { ...e };
}

function revertExt() {
  if (extSaved.value) ext.value = { ...extSaved.value };
}

// Preview of the final config
const previewText = ref<string | null>(null);
async function preview() {
  const c = service.client;
  if (!c) return;
  busy.value = "preview";
  try {
    previewText.value = await c.kernelPreview();
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    busy.value = null;
  }
}

onMounted(() => {
  void load();
  void loadExt();
  timer = window.setInterval(() => void load(), 10000);
});
onUnmounted(() => window.clearInterval(timer));
watch(
  () => service.connected,
  (c) => {
    if (c) {
      void load();
      void loadExt();
    }
  },
);
</script>

<template>
  <div>
    <PageHeader title="订阅" description="内置内核使用的订阅、每个订阅的规则编辑，以及对所有订阅生效的全局扩展配置和脚本。">
      <NButton size="small" quaternary :disabled="!service.connected" :loading="busy === 'preview'" @click="preview">
        <template #icon><Eye :size="14" /></template>
        预览最终配置
      </NButton>
    </PageHeader>
    <ServiceCallout />
    <NAlert v-if="loadError && service.connected" type="error" :bordered="false" class="block">{{ loadError }}</NAlert>

    <!-- Subscriptions -->
    <section class="card section">
      <h2 class="card-title">订阅</h2>
      <div v-if="view?.profiles.length" class="profiles">
        <NRadioGroup :value="view.active" :disabled="!service.connected">
          <div v-for="p in view.profiles" :key="p.id" class="profile">
            <NRadio :value="p.id" :disabled="busy !== null" @update:checked="(v: boolean) => v && act(p, 'activate')" />
            <div class="p-info">
              <div class="p-name">
                {{ p.name }}
                <NTag v-if="p.id === view.active" size="tiny" type="success" :bordered="false">使用中</NTag>
                <NTag v-if="!p.url" size="tiny" :bordered="false">粘贴导入</NTag>
                <NTag v-if="editedCount(p)" size="tiny" type="info" :bordered="false">已编辑规则 {{ editedCount(p) }}</NTag>
              </div>
              <div class="p-meta muted">
                更新于 {{ p.updated_ms ? new Date(p.updated_ms).toLocaleString() : "—" }}
                <template v-if="p.usage && p.usage.total">
                  · 已用 {{ formatBytes(p.usage.upload + p.usage.download) }} / {{ formatBytes(p.usage.total) }}
                </template>
                <template v-if="p.usage?.expire"> · 到期 {{ new Date(p.usage.expire * 1000).toLocaleDateString() }}</template>
              </div>
              <NProgress
                v-if="usagePercent(p) !== null"
                type="line"
                :percentage="usagePercent(p)!"
                :show-indicator="false"
                :height="4"
                class="p-bar"
              />
            </div>
            <NButton size="tiny" quaternary :disabled="busy !== null" @click="ruleTarget = p">
              <template #icon><ListFilter :size="13" /></template>
              规则
            </NButton>
            <NButton size="tiny" quaternary :disabled="busy !== null" @click="openRaw(p)">
              <template #icon><FileCode :size="13" /></template>
              编辑
            </NButton>
            <NButton v-if="p.url" size="tiny" quaternary :loading="busy === `update:${p.id}`" :disabled="busy !== null" @click="act(p, 'update')">
              <template #icon><RefreshCw :size="13" /></template>
              更新
            </NButton>
            <NPopconfirm positive-text="删除" negative-text="取消" @positive-click="act(p, 'delete')">
              <template #trigger>
                <NButton size="tiny" quaternary type="error" :disabled="busy !== null">删除</NButton>
              </template>
              删除订阅“{{ p.name }}”及其规则编辑？
            </NPopconfirm>
          </div>
        </NRadioGroup>
      </div>
      <div v-else class="muted small line">还没有订阅。没有订阅时，内置内核把所有流量直连并线。</div>

      <div class="add">
        <div class="add-row">
          <NInput v-model:value="addName" size="small" placeholder="名称（可选）" class="add-name" />
          <NInput
            v-if="!pasteMode"
            v-model:value="addUrl"
            size="small"
            placeholder="Clash / mihomo 格式的订阅链接"
            class="add-url"
            @keyup.enter="addProfile"
          />
          <NButton
            size="small"
            type="primary"
            :disabled="!service.connected || (pasteMode ? !addText.trim() : !addUrl.trim())"
            :loading="busy === 'add'"
            @click="addProfile"
          >
            {{ pasteMode ? "导入" : "添加" }}
          </NButton>
          <NButton size="small" quaternary @click="pasteMode = !pasteMode">{{ pasteMode ? "改用链接" : "粘贴配置" }}</NButton>
        </div>
        <NInput
          v-if="pasteMode"
          v-model:value="addText"
          type="textarea"
          size="small"
          :autosize="{ minRows: 4, maxRows: 10 }"
          placeholder="粘贴完整的 Clash / mihomo YAML 配置"
          class="mono"
        />
      </div>
    </section>

    <!-- Global extension -->
    <section class="card section">
      <div class="section-head">
        <div>
          <h2 class="card-title">全局扩展</h2>
          <p class="hint">
            对所有订阅生效，顺序：订阅 → 订阅的规则编辑 → 扩展配置 → 扩展脚本 → VeNet 的端口、TUN、DNS 覆写与并线。保存前会用当前订阅试运行，出错不会保存。
          </p>
        </div>
      </div>
      <NTabs v-if="ext" v-model:value="extTab" type="line" size="small">
        <NTabPane name="merge" tab="扩展配置（YAML）">
          <NInput v-model:value="ext.merge" type="textarea" :autosize="{ minRows: 12, maxRows: 28 }" class="mono code" spellcheck="false" />
        </NTabPane>
        <NTabPane name="script" tab="扩展脚本（JavaScript）">
          <NInput v-model:value="ext.script" type="textarea" :autosize="{ minRows: 12, maxRows: 28 }" class="mono code" spellcheck="false" />
        </NTabPane>
      </NTabs>
      <div v-else class="muted small">读取中…</div>
      <div class="buttons">
        <NButton size="small" type="primary" :disabled="!extDirty || !service.connected" :loading="busy === 'ext'" @click="saveExt">
          保存并应用
        </NButton>
        <NButton size="small" quaternary :disabled="!extDirty" @click="revertExt">撤销修改</NButton>
      </div>
    </section>

    <RuleEditor :profile="ruleTarget" @close="closeRules" />

    <NModal
      :show="rawTarget !== null"
      preset="card"
      :title="`编辑配置文件 · ${rawTarget?.name ?? ''}`"
      style="width: min(900px, 94vw)"
      :mask-closable="false"
      @update:show="(v: boolean) => !v && (rawTarget = null)"
    >
      <NAlert v-if="rawTarget?.url" type="warning" :bordered="false" class="block">
        这是订阅链接的内容，下次更新订阅时会被覆盖。想长期保留的改动请用“规则”编辑或全局扩展。
      </NAlert>
      <NInput
        v-model:value="rawText"
        type="textarea"
        :loading="rawLoading"
        :autosize="{ minRows: 16, maxRows: 30 }"
        class="mono code"
        spellcheck="false"
      />
      <template #footer>
        <div class="footer">
          <NButton size="small" @click="rawTarget = null">取消</NButton>
          <NButton size="small" type="primary" :loading="busy === 'raw'" @click="saveRaw">保存并应用</NButton>
        </div>
      </template>
    </NModal>

    <NModal
      :show="previewText !== null"
      preset="card"
      title="最终配置预览（mihomo 实际使用，密钥已隐藏）"
      style="width: min(900px, 94vw)"
      @update:show="(v: boolean) => !v && (previewText = null)"
    >
      <NInput :value="previewText ?? ''" type="textarea" readonly :autosize="{ minRows: 16, maxRows: 34 }" class="mono code" />
    </NModal>
  </div>
</template>

<style scoped>
.block {
  margin-bottom: 14px;
}
.section {
  padding: 18px 20px;
  margin-bottom: 14px;
}
.section-head {
  margin-bottom: 8px;
}
.hint {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.6;
}
.small {
  font-size: 12px;
}
.line {
  margin: 8px 0;
}
.profiles {
  margin-top: 10px;
}
.profiles :deep(.n-radio-group) {
  display: block;
}
.profile {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 0;
  border-top: 1px solid var(--border);
}
.p-info {
  flex: 1;
  min-width: 0;
  margin-left: 4px;
}
.p-name {
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  font-size: 13px;
  flex-wrap: wrap;
}
.p-meta {
  font-size: 12px;
  margin-top: 2px;
}
.p-bar {
  margin-top: 4px;
  max-width: 260px;
}
.add {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 12px;
}
.add-row {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.add-name {
  width: 140px;
}
.add-url {
  flex: 1;
  min-width: 200px;
}
.code :deep(textarea) {
  font-size: 12.5px;
  line-height: 1.55;
}
.buttons {
  display: flex;
  gap: 8px;
  margin-top: 12px;
}
.footer {
  display: flex;
  justify-content: flex-end;
  gap: 8px;
}
</style>
