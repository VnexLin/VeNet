<script setup lang="ts">
// Bundled mihomo ("内置内核"): subscriptions and settings.
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NInput,
  NInputNumber,
  NPopconfirm,
  NProgress,
  NRadio,
  NRadioButton,
  NRadioGroup,
  NSwitch,
  NTag,
  useMessage,
} from "naive-ui";
import { useServiceStore } from "@/stores/service";
import { useTakeoverStore } from "@/stores/takeover";
import type { KernelSettings, KernelView, ProfileEntry } from "@/api/types";
import { errorMessage, formatBytes, formatUptime } from "@/utils/format";

const service = useServiceStore();
const takeover = useTakeoverStore();
const message = useMessage();

const view = ref<KernelView | null>(null);
const loadError = ref<string | null>(null);
const busy = ref<string | null>(null);
let timer: number | undefined;

const isBuiltin = computed(() => takeover.status?.mode === "builtin");

async function load() {
  const c = service.client;
  if (!c) return;
  try {
    accept(await c.kernel());
    loadError.value = null;
  } catch (e) {
    loadError.value = errorMessage(e);
  }
}

// ---- settings form (edited locally, saved explicitly) ----
const form = reactive<KernelSettings>({
  mixed_port: 7890,
  allow_lan: false,
  mode: "rule",
  tun: false,
  dns: { enabled: false, enhanced_mode: "fake-ip", nameservers: [], default_nameservers: [], ipv6: false },
  bond_direct: true,
  bond_nodes: false,
});
const nameservers = ref("");
const bootstrap = ref("");
const loadedSettings = ref("");

function settingsOf(v: KernelView): KernelSettings {
  return {
    mixed_port: v.mixed_port,
    allow_lan: v.allow_lan,
    mode: v.mode,
    tun: v.tun,
    dns: { ...v.dns },
    bond_direct: v.bond_direct,
    bond_nodes: v.bond_nodes,
  };
}

function current(): KernelSettings {
  // The mode is switched live (sidebar / proxies page); keep the saved one.
  const lines = (t: string) =>
    t
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);
  return { ...form, mode: view.value?.mode ?? form.mode, dns: { ...form.dns, nameservers: lines(nameservers.value), default_nameservers: lines(bootstrap.value) } };
}

const dirty = computed(() => loadedSettings.value !== "" && JSON.stringify(current()) !== loadedSettings.value);

function accept(v: KernelView) {
  const wasDirty = dirty.value;
  view.value = v;
  // Don't overwrite what the user is editing during background refreshes.
  if (!wasDirty) {
    const s = settingsOf(v);
    Object.assign(form, s, { dns: { ...s.dns } });
    nameservers.value = s.dns.nameservers.join("\n");
    bootstrap.value = s.dns.default_nameservers.join("\n");
    loadedSettings.value = JSON.stringify(current());
  }
}

async function run(key: string, fn: () => Promise<KernelView>, ok: string) {
  busy.value = key;
  try {
    const v = await fn();
    loadedSettings.value = "";
    accept(v);
    message.success(ok);
    void takeover.refresh();
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    busy.value = null;
  }
}

function save() {
  const c = service.client;
  if (c) void run("save", () => c.setKernelSettings(current()), isBuiltin.value && takeover.on ? "已保存，内置内核已按新设置重启" : "已保存");
}

function reset() {
  loadedSettings.value = "";
  if (view.value) accept(view.value);
}

// ---- subscriptions ----
const addName = ref("");
const addUrl = ref("");
const addText = ref("");
const pasteMode = ref(false);

function addProfile() {
  const c = service.client;
  if (!c) return;
  const url = pasteMode.value ? null : addUrl.value.trim();
  const text = pasteMode.value ? addText.value : null;
  void run("add", () => c.addProfile(addName.value.trim(), url, text), "已添加订阅").then(() => {
    addName.value = "";
    addUrl.value = "";
    addText.value = "";
  });
}

function act(p: ProfileEntry, action: "update" | "activate" | "delete") {
  const c = service.client;
  if (!c) return;
  const text = { update: `已更新 ${p.name}`, activate: `已切换到 ${p.name}`, delete: `已删除 ${p.name}` }[action];
  void run(`${action}:${p.id}`, () => c.profileAction(p.id, action), text);
}

function usagePercent(p: ProfileEntry): number | null {
  const u = p.usage;
  if (!u || !u.total) return null;
  return Math.min(100, Math.round(((u.upload + u.download) / u.total) * 100));
}

function expireText(p: ProfileEntry): string | null {
  const e = p.usage?.expire;
  if (!e) return null;
  return new Date(e * 1000).toLocaleDateString();
}

function updatedText(ms: number): string {
  return ms ? new Date(ms).toLocaleString() : "—";
}

const statusTag = computed(() => {
  const st = view.value?.status;
  if (!st) return { type: "default" as const, text: "—" };
  if (!st.exe_found) return { type: "error" as const, text: "找不到 mihomo.exe" };
  if (st.running) return { type: "success" as const, text: `运行中 · PID ${st.pid}` };
  return { type: "default" as const, text: "未运行" };
});

onMounted(() => {
  void load();
  timer = window.setInterval(() => void load(), 5000);
});
onUnmounted(() => window.clearInterval(timer));
watch(
  () => service.connected,
  (c) => c && void load(),
);
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <div>
        <h2 class="card-title">
          内置内核
          <span v-if="view?.status.version" class="muted ver">mihomo {{ view.status.version }}</span>
        </h2>
        <p class="hint">
          “内置内核”模式下，VeNet 运行 mihomo：按订阅的规则分流，走代理的流量发往节点，直连流量交给 VeNet 按连接并线到多张网卡。
        </p>
      </div>
      <NTag size="small" :type="statusTag.type" :bordered="false">{{ statusTag.text }}</NTag>
    </div>

    <NAlert v-if="loadError && service.connected" type="error" :bordered="false" class="alert">{{ loadError }}</NAlert>
    <NAlert v-else-if="!isBuiltin" type="info" :bordered="false" class="alert">
      当前不是内置内核模式。可以先在这里添加订阅、调整设置，再在上方“接管网络”中切换到「内置内核」。
    </NAlert>
    <div v-if="view?.status.running && view.status.uptime_secs != null" class="muted small line">
      已运行 {{ formatUptime(view.status.uptime_secs) }}
      <template v-if="view.status.recent_restarts">· 两分钟内意外重启 {{ view.status.recent_restarts }} 次</template>
    </div>
    <div v-else-if="view?.status.last_exit" class="muted small line">上次退出：{{ view.status.last_exit }}</div>

    <!-- Subscriptions -->
    <h3 class="sub-title">订阅</h3>
    <div v-if="view?.profiles.length" class="profiles">
      <NRadioGroup :value="view.active" :disabled="!service.connected">
        <div v-for="p in view.profiles" :key="p.id" class="profile">
          <NRadio :value="p.id" :disabled="busy !== null" @update:checked="(v: boolean) => v && act(p, 'activate')" />
          <div class="p-info">
            <div class="p-name">
              {{ p.name }}
              <NTag v-if="p.id === view.active" size="tiny" type="success" :bordered="false">使用中</NTag>
              <NTag v-if="!p.url" size="tiny" :bordered="false">粘贴导入</NTag>
            </div>
            <div class="p-meta muted">
              更新于 {{ updatedText(p.updated_ms) }}
              <template v-if="p.usage && p.usage.total">
                · 已用 {{ formatBytes(p.usage.upload + p.usage.download) }} / {{ formatBytes(p.usage.total) }}
              </template>
              <template v-if="expireText(p)"> · 到期 {{ expireText(p) }}</template>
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
          <NButton
            v-if="p.url"
            size="tiny"
            quaternary
            :loading="busy === `update:${p.id}`"
            :disabled="busy !== null"
            @click="act(p, 'update')"
          >
            更新
          </NButton>
          <NPopconfirm positive-text="删除" negative-text="取消" @positive-click="act(p, 'delete')">
            <template #trigger>
              <NButton size="tiny" quaternary type="error" :disabled="busy !== null">删除</NButton>
            </template>
            删除订阅“{{ p.name }}”？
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

    <!-- Settings -->
    <h3 class="sub-title">设置</h3>
    <div class="form">
      <span class="label">接管方式</span>
      <div class="field">
        <NRadioGroup v-model:value="form.tun" size="small">
          <NRadioButton :value="false">系统代理</NRadioButton>
          <NRadioButton :value="true" :disabled="view ? !view.can_tun && !form.tun : false">TUN 虚拟网卡</NRadioButton>
        </NRadioGroup>
        <span v-if="view && !view.can_tun" class="muted small">TUN 需要安装并使用内核服务</span>
        <span v-else class="muted small">TUN 能接管不走系统代理的程序（游戏、命令行等）</span>
      </div>

      <span class="label">混合端口</span>
      <div class="field">
        <NInputNumber v-model:value="form.mixed_port" size="small" :min="1024" :max="65535" :show-button="false" class="port" />
        <span class="muted small">HTTP 与 SOCKS5 共用</span>
      </div>

      <span class="label">局域网连接</span>
      <div class="field">
        <NSwitch v-model:value="form.allow_lan" size="small" />
        <span class="muted small">{{ form.allow_lan ? `允许局域网内其他设备通过本机 IP:${form.mixed_port} 使用代理（无密码，仅在可信网络开启）` : "只允许本机使用" }}</span>
      </div>

      <span class="label">并线</span>
      <div class="field col">
        <label class="check"><NSwitch v-model:value="form.bond_direct" size="small" /> 直连流量经 VeNet 并线</label>
        <label class="check">
          <NSwitch v-model:value="form.bond_nodes" size="small" /> 连接代理节点也经 VeNet 并线
          <span class="muted small">（每个节点连接仍只走一条线；UDP 类节点如 Hysteria2 / TUIC 需 VeNet 转发 UDP）</span>
        </label>
      </div>

      <span class="label">DNS 覆写</span>
      <div class="field col">
        <label class="check">
          <NSwitch v-model:value="form.dns.enabled" size="small" />
          {{ form.dns.enabled ? "用下面的设置替换订阅里的 DNS" : "使用订阅自带的 DNS 设置" }}
        </label>
        <template v-if="form.dns.enabled">
          <NRadioGroup v-model:value="form.dns.enhanced_mode" size="small">
            <NRadioButton value="fake-ip">fake-ip</NRadioButton>
            <NRadioButton value="redir-host">redir-host</NRadioButton>
          </NRadioGroup>
          <div class="dns-grid">
            <div>
              <div class="muted small">DNS 服务器（每行一个，支持 DoH / DoT）</div>
              <NInput v-model:value="nameservers" type="textarea" size="small" :autosize="{ minRows: 2, maxRows: 6 }" class="mono" />
            </div>
            <div>
              <div class="muted small">引导 DNS（解析上面的域名，用普通 IP）</div>
              <NInput v-model:value="bootstrap" type="textarea" size="small" :autosize="{ minRows: 2, maxRows: 6 }" class="mono" />
            </div>
          </div>
          <label class="check"><NSwitch v-model:value="form.dns.ipv6" size="small" /> 解析 IPv6</label>
        </template>
      </div>
    </div>
    <div class="buttons">
      <NButton size="small" type="primary" :disabled="!dirty || !service.connected" :loading="busy === 'save'" @click="save">保存设置</NButton>
      <NButton size="small" quaternary :disabled="!dirty" @click="reset">撤销修改</NButton>
    </div>
  </section>
</template>

<style scoped>
.section {
  padding: 18px 20px;
  margin-bottom: 14px;
}
.section-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
  margin-bottom: 10px;
}
.ver {
  font-size: 12px;
  font-weight: 400;
  margin-left: 6px;
}
.hint {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.6;
}
.alert {
  margin-bottom: 12px;
}
.small {
  font-size: 12px;
}
.line {
  margin-bottom: 8px;
}
.sub-title {
  font-size: 13px;
  font-weight: 600;
  margin: 16px 0 8px;
}
.profiles :deep(.n-radio-group) {
  display: block;
}
.profile {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 8px 0;
  border-top: 1px solid var(--border);
}
.p-info {
  flex: 1;
  min-width: 0;
}
.p-name {
  display: flex;
  align-items: center;
  gap: 6px;
  font-weight: 600;
  font-size: 13px;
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
  margin-top: 8px;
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
.form {
  display: grid;
  grid-template-columns: 88px 1fr;
  gap: 12px 16px;
  align-items: center;
  font-size: 13px;
}
.label {
  color: var(--text-3);
  align-self: start;
  padding-top: 4px;
}
.field {
  display: flex;
  align-items: center;
  gap: 10px;
  flex-wrap: wrap;
  min-width: 0;
}
.field.col {
  flex-direction: column;
  align-items: flex-start;
}
.check {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
}
.port {
  width: 110px;
}
.dns-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
  width: 100%;
}
.buttons {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
@media (max-width: 720px) {
  .form {
    grid-template-columns: 1fr;
  }
  .dns-grid {
    grid-template-columns: 1fr;
  }
}
</style>
