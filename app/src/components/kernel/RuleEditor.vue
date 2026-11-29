<script setup lang="ts">
// Rule edits of one subscription (prepend / append / disable), like Clash Verge's rule editor.
import { computed, ref, watch } from "vue";
import { NAlert, NButton, NCheckbox, NInput, NModal, NSelect, NTag, useMessage } from "naive-ui";
import { Search, Trash2, Undo2 } from "@lucide/vue";
import { useServiceStore } from "@/stores/service";
import type { ProfileEntry, ProfileOutline } from "@/api/types";
import { errorMessage } from "@/utils/format";

const props = defineProps<{ profile: ProfileEntry | null }>();
const emit = defineEmits<{ close: [] }>();
const service = useServiceStore();
const message = useMessage();

const outline = ref<ProfileOutline | null>(null);
const loadError = ref<string | null>(null);
const prepend = ref<string[]>([]);
const append = ref<string[]>([]);
const removed = ref<Set<string>>(new Set());
const saving = ref(false);
const query = ref("");

const RULE_TYPES = [
  "DOMAIN",
  "DOMAIN-SUFFIX",
  "DOMAIN-KEYWORD",
  "DOMAIN-REGEX",
  "GEOSITE",
  "IP-CIDR",
  "IP-CIDR6",
  "IP-SUFFIX",
  "IP-ASN",
  "GEOIP",
  "SRC-GEOIP",
  "SRC-IP-CIDR",
  "SRC-PORT",
  "DST-PORT",
  "IN-PORT",
  "NETWORK",
  "PROCESS-NAME",
  "PROCESS-PATH",
  "RULE-SET",
  "MATCH",
].map((v) => ({ label: v, value: v }));
const IP_TYPES = new Set(["IP-CIDR", "IP-CIDR6", "IP-SUFFIX", "IP-ASN", "GEOIP", "RULE-SET"]);

const kind = ref("DOMAIN-SUFFIX");
const payload = ref("");
const policy = ref("DIRECT");
const noResolve = ref(false);

const policyOptions = computed(() => {
  const o = outline.value;
  const builtin = ["DIRECT", "REJECT", "REJECT-DROP", "PASS"];
  return [
    { type: "group", label: "内置", key: "b", children: builtin.map((v) => ({ label: v === "DIRECT" ? "DIRECT（经 VeNet 并线）" : v, value: v })) },
    { type: "group", label: "策略组", key: "g", children: (o?.groups ?? []).map((v) => ({ label: v, value: v })) },
    { type: "group", label: "节点", key: "p", children: (o?.proxies ?? []).map((v) => ({ label: v, value: v })) },
  ];
});

const newRule = computed(() => {
  const p = payload.value.trim();
  if (kind.value === "MATCH") return `MATCH,${policy.value}`;
  if (!p) return "";
  return `${kind.value},${p},${policy.value}${noResolve.value && IP_TYPES.has(kind.value) ? ",no-resolve" : ""}`;
});

async function load() {
  const c = service.client;
  if (!c || !props.profile) return;
  outline.value = null;
  loadError.value = null;
  try {
    const o = await c.profileOutline(props.profile.id);
    outline.value = o;
    prepend.value = [...o.edits.prepend];
    append.value = [...o.edits.append];
    removed.value = new Set(o.edits.delete);
  } catch (e) {
    loadError.value = errorMessage(e);
  }
}

watch(
  () => props.profile?.id,
  (id) => id && void load(),
  { immediate: true },
);

function add(where: "prepend" | "append") {
  const r = newRule.value;
  if (!r) return;
  (where === "prepend" ? prepend : append).value.push(r);
  if (kind.value !== "MATCH") payload.value = "";
}

function toggle(r: string) {
  const s = new Set(removed.value);
  if (s.has(r)) s.delete(r);
  else s.add(r);
  removed.value = s;
}

const LIMIT = 500;
const filtered = computed(() => {
  const q = query.value.trim().toLowerCase();
  const all = (outline.value?.rules ?? []).map((r, i) => ({ r, i }));
  return q ? all.filter((x) => x.r.toLowerCase().includes(q)) : all;
});
const shown = computed(() => filtered.value.slice(0, LIMIT));
const matches = (r: string) => !query.value.trim() || r.toLowerCase().includes(query.value.trim().toLowerCase());

const dirty = computed(() => {
  const o = outline.value;
  if (!o) return false;
  return (
    JSON.stringify(prepend.value) !== JSON.stringify(o.edits.prepend) ||
    JSON.stringify(append.value) !== JSON.stringify(o.edits.append) ||
    JSON.stringify([...removed.value].sort()) !== JSON.stringify([...o.edits.delete].sort())
  );
});

async function save() {
  const c = service.client;
  if (!c || !props.profile) return;
  saving.value = true;
  try {
    const o = await c.setProfileRules(props.profile.id, {
      prepend: prepend.value,
      append: append.value,
      delete: [...removed.value],
    });
    outline.value = o;
    message.success("规则已保存并应用");
    emit("close");
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <NModal
    :show="profile !== null"
    preset="card"
    :title="`编辑规则 · ${profile?.name ?? ''}`"
    style="width: min(920px, 94vw)"
    :mask-closable="!dirty"
    @update:show="(v: boolean) => !v && emit('close')"
  >
    <NAlert v-if="loadError" type="error" :bordered="false" class="block">{{ loadError }}</NAlert>
    <template v-else>
      <p class="muted hint">
        添加的规则和停用的订阅规则会单独保存，更新订阅后依然有效。规则从上往下匹配；MATCH 始终在最后。DIRECT 的流量会经 VeNet 并线。
      </p>

      <div class="add">
        <NSelect v-model:value="kind" :options="RULE_TYPES" size="small" filterable class="type" />
        <NInput
          v-model:value="payload"
          size="small"
          :disabled="kind === 'MATCH'"
          :placeholder="kind === 'MATCH' ? '（MATCH 没有内容）' : '内容，例如 example.com、10.0.0.0/8、chrome.exe'"
          class="payload"
          @keyup.enter="add('prepend')"
        />
        <NSelect v-model:value="policy" :options="policyOptions" size="small" filterable class="policy" />
        <NCheckbox v-if="IP_TYPES.has(kind)" v-model:checked="noResolve" size="small">no-resolve</NCheckbox>
        <NButton size="small" type="primary" :disabled="!newRule" @click="add('prepend')">添加到最前</NButton>
        <NButton size="small" :disabled="!newRule" @click="add('append')">添加到最后</NButton>
      </div>
      <div v-if="newRule" class="preview mono">{{ newRule }}</div>

      <NInput v-model:value="query" size="small" clearable placeholder="筛选规则" class="search">
        <template #prefix><Search :size="14" /></template>
      </NInput>

      <div class="list">
        <div v-if="!outline" class="muted pad">读取中…</div>
        <template v-else>
          <div v-for="(r, i) in prepend" v-show="matches(r)" :key="`p${i}`" class="rule added">
            <NTag size="tiny" type="success" :bordered="false">前置</NTag>
            <span class="text mono">{{ r }}</span>
            <NButton size="tiny" quaternary title="删除" @click="prepend.splice(i, 1)">
              <template #icon><Trash2 :size="13" /></template>
            </NButton>
          </div>
          <div v-for="x in shown" :key="`o${x.i}`" class="rule" :class="{ off: removed.has(x.r) }">
            <span class="idx muted">{{ x.i + 1 }}</span>
            <span class="text mono">{{ x.r }}</span>
            <NButton size="tiny" quaternary :title="removed.has(x.r) ? '恢复' : '停用这条订阅规则'" @click="toggle(x.r)">
              <template #icon><component :is="removed.has(x.r) ? Undo2 : Trash2" :size="13" /></template>
            </NButton>
          </div>
          <div v-if="filtered.length > LIMIT" class="muted pad">只显示前 {{ LIMIT }} 条（共 {{ filtered.length }} 条），用筛选查找其他规则。</div>
          <div v-for="(r, i) in append" v-show="matches(r)" :key="`a${i}`" class="rule added">
            <NTag size="tiny" type="info" :bordered="false">后置</NTag>
            <span class="text mono">{{ r }}</span>
            <NButton size="tiny" quaternary title="删除" @click="append.splice(i, 1)">
              <template #icon><Trash2 :size="13" /></template>
            </NButton>
          </div>
        </template>
      </div>
    </template>
    <template #footer>
      <div class="footer">
        <span class="muted small">
          前置 {{ prepend.length }} · 后置 {{ append.length }} · 停用 {{ removed.size }} · 订阅规则 {{ outline?.rules.length ?? 0 }}
        </span>
        <NButton size="small" @click="emit('close')">取消</NButton>
        <NButton size="small" type="primary" :disabled="!dirty" :loading="saving" @click="save">保存并应用</NButton>
      </div>
    </template>
  </NModal>
</template>

<style scoped>
.block {
  margin-bottom: 12px;
}
.hint {
  margin: 0 0 12px;
  font-size: 12.5px;
  line-height: 1.6;
}
.add {
  display: flex;
  gap: 8px;
  align-items: center;
  flex-wrap: wrap;
}
.type {
  width: 160px;
}
.payload {
  flex: 1;
  min-width: 180px;
}
.policy {
  width: 200px;
}
.preview {
  font-size: 12px;
  color: var(--text-2);
  margin: 6px 0 0;
}
.search {
  margin: 12px 0 8px;
}
.list {
  max-height: 46vh;
  overflow: auto;
  border: 1px solid var(--border);
  border-radius: 8px;
}
.pad {
  padding: 10px 12px;
  font-size: 12.5px;
}
.rule {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 4px 8px 4px 12px;
  border-bottom: 1px solid var(--border);
  font-size: 12.5px;
}
.rule.added {
  background: color-mix(in srgb, var(--accent) 6%, transparent);
}
.rule.off .text {
  text-decoration: line-through;
  color: var(--text-3);
}
.idx {
  width: 36px;
  flex-shrink: 0;
  font-size: 11px;
  text-align: right;
}
.text {
  flex: 1;
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.footer {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  gap: 8px;
}
.footer .small {
  margin-right: auto;
  font-size: 12px;
}
</style>
