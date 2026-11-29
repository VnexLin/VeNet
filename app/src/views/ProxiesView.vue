<script setup lang="ts">
// Proxy panel for the built-in kernel: groups & nodes, latency, rules, connections.
import { computed, h, onMounted, onUnmounted, reactive, ref, shallowRef, watch } from "vue";
import {
  NAlert,
  NButton,
  NDataTable,
  NInput,
  NPopconfirm,
  NRadioButton,
  NRadioGroup,
  NTabPane,
  NTabs,
  NTag,
  useMessage,
  type DataTableColumns,
} from "naive-ui";
import { ChevronDown, ChevronRight, Gauge, Globe, RefreshCw, Search, X } from "@lucide/vue";
import { RouterLink } from "vue-router";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import { useServiceStore } from "@/stores/service";
import { PROXY_MODE_TEXT, useKernelStore } from "@/stores/kernel";
import { MODE_TEXT, useTakeoverStore } from "@/stores/takeover";
import { useTakeoverActions } from "@/composables/useTakeoverActions";
import { formatProblem } from "@/utils/errors";
import type { PanelConn, PanelGroup, PanelMember, PanelRule, ProxiesView, ProxyMode } from "@/api/types";
import { errorMessage, formatBytes, formatDuration } from "@/utils/format";

const service = useServiceStore();
const kernel = useKernelStore();
const message = useMessage();

const tab = ref<"proxies" | "rules" | "conns">("proxies");
const view = shallowRef<ProxiesView | null>(null);
const error = ref<string | null>(null);
const loading = ref(false);
let timer: number | undefined;

// Delays measured in this session override the ones mihomo reports.
const delays = reactive<Record<string, number>>({});
const testing = reactive<Record<string, boolean>>({});
const collapsed = reactive<Record<string, boolean>>({});
const selecting = ref<string | null>(null);

const notRunning = computed(() => error.value?.includes("VN-A611") ?? false);
const takeover = useTakeoverStore();
const takeoverActions = useTakeoverActions();
/** Why mihomo is not running: another mode, no subscription, or a start problem. */
const idleReason = computed<"mode" | "profile" | "starting">(() => {
  if (!kernel.active) return "mode";
  if (!kernel.hasProfile) return "profile";
  return "starting";
});
const startProblem = computed(() => {
  const p = takeover.status?.problem;
  return p && p.code.startsWith("VN-T4") ? formatProblem(p) : null;
});

async function useBuiltin() {
  // Only the mode changes; the takeover stays as it is (off → standby).
  await takeoverActions.setMode("builtin");
  await kernel.refresh();
  window.setTimeout(() => void loadProxies(), 800);
}

async function loadProxies() {
  const c = service.client;
  if (!c) return;
  loading.value = true;
  try {
    view.value = await c.panelProxies();
    error.value = null;
    kernel.mode = view.value.mode;
  } catch (e) {
    error.value = errorMessage(e);
  } finally {
    loading.value = false;
  }
}

function delayOf(m: PanelMember): number | null {
  return delays[m.name] ?? m.delay;
}

function delayClass(d: number | null) {
  if (d === null) return "none";
  if (d === 0) return "bad";
  if (d < 300) return "good";
  if (d < 800) return "mid";
  return "bad";
}

function delayText(d: number | null) {
  if (d === null) return "—";
  return d === 0 ? "超时" : `${d} ms`;
}

/** VeNet's own members get readable names. */
function memberLabel(name: string) {
  if (name === "VeNet-Auto") return "直连 · 经 VeNet 并线";
  if (name === "VeNet-Core") return "VeNet 并线入口";
  return name;
}

async function select(g: PanelGroup, m: PanelMember) {
  const c = service.client;
  if (!c || !g.selectable || g.now === m.name) return;
  selecting.value = `${g.name}/${m.name}`;
  try {
    await c.panelSelect(g.name, m.name);
    await loadProxies();
  } catch (e) {
    message.error(errorMessage(e), { duration: 6000, closable: true });
  } finally {
    selecting.value = null;
  }
}

async function testOne(m: PanelMember) {
  const c = service.client;
  if (!c || testing[m.name]) return;
  testing[m.name] = true;
  try {
    Object.assign(delays, await c.panelDelay({ name: m.name }));
  } catch (e) {
    message.error(errorMessage(e), { duration: 6000, closable: true });
  } finally {
    testing[m.name] = false;
  }
}

async function testGroup(g: PanelGroup) {
  const c = service.client;
  const key = `group:${g.name}`;
  if (!c || testing[key]) return;
  testing[key] = true;
  try {
    const r = await c.panelDelay({ group: g.name });
    // Members missing from the result failed.
    for (const m of g.members) delays[m.name] = r[m.name] ?? 0;
  } catch (e) {
    message.error(errorMessage(e), { duration: 6000, closable: true });
  } finally {
    testing[key] = false;
  }
}

async function setMode(m: ProxyMode) {
  try {
    await kernel.setMode(m);
    message.success(`已切换到${PROXY_MODE_TEXT[m]}模式`);
    await loadProxies();
  } catch (e) {
    message.error(errorMessage(e), { duration: 6000, closable: true });
  }
}

// ---------------------------------------------------------------- rules ----
const rules = shallowRef<PanelRule[]>([]);
const ruleQuery = ref("");
const rulesError = ref<string | null>(null);

async function loadRules() {
  const c = service.client;
  if (!c) return;
  try {
    rules.value = await c.panelRules();
    rulesError.value = null;
  } catch (e) {
    rulesError.value = errorMessage(e);
  }
}

const ruleRows = computed(() => {
  const q = ruleQuery.value.trim().toLowerCase();
  const all = rules.value.map((r, i) => ({ ...r, index: i + 1 }));
  return q ? all.filter((r) => `${r.type} ${r.payload} ${r.proxy}`.toLowerCase().includes(q)) : all;
});

const ruleColumns: DataTableColumns<PanelRule & { index: number }> = [
  { title: "#", key: "index", width: 64 },
  { title: "类型", key: "type", width: 150 },
  { title: "内容", key: "payload", ellipsis: { tooltip: true } },
  { title: "策略", key: "proxy", width: 200, render: (r) => memberLabel(r.proxy) },
];

// ---------------------------------------------------------- connections ----
const conns = shallowRef<PanelConn[]>([]);
const totals = ref({ up: 0, down: 0 });
const connQuery = ref("");
const connsError = ref<string | null>(null);
const now = ref(Date.now());

async function loadConns() {
  const c = service.client;
  if (!c) return;
  now.value = Date.now();
  try {
    const v = await c.panelConnections();
    conns.value = v.connections;
    totals.value = { up: v.upload_total, down: v.download_total };
    connsError.value = null;
  } catch (e) {
    connsError.value = errorMessage(e);
  }
}

async function closeConn(id?: string) {
  const c = service.client;
  if (!c) return;
  try {
    await c.panelClose(id);
    await loadConns();
  } catch (e) {
    message.error(errorMessage(e), { duration: 6000, closable: true });
  }
}

const connRows = computed(() => {
  const q = connQuery.value.trim().toLowerCase();
  const all = [...conns.value].sort((a, b) => b.start.localeCompare(a.start));
  return q
    ? all.filter((c) => `${c.target} ${c.process} ${c.rule} ${c.chains.join(" ")}`.toLowerCase().includes(q))
    : all;
});

const connColumns: DataTableColumns<PanelConn> = [
  {
    title: "目标",
    key: "target",
    ellipsis: { tooltip: true },
    render: (c) => h("span", [h("span", { class: "net" }, c.network.toUpperCase()), " ", c.target]),
  },
  { title: "进程", key: "process", width: 140, ellipsis: { tooltip: true } },
  { title: "规则", key: "rule", width: 180, ellipsis: { tooltip: true } },
  {
    title: "链路",
    key: "chains",
    width: 200,
    ellipsis: { tooltip: true },
    render: (c) => [...c.chains].reverse().map(memberLabel).join(" → "),
  },
  { title: "↑", key: "upload", width: 90, render: (c) => formatBytes(c.upload) },
  { title: "↓", key: "download", width: 90, render: (c) => formatBytes(c.download) },
  {
    title: "时长",
    key: "start",
    width: 90,
    render: (c) => {
      const t = Date.parse(c.start);
      return Number.isNaN(t) ? "—" : formatDuration(Math.max(0, now.value - t));
    },
  },
  {
    title: "",
    key: "close",
    width: 44,
    render: (c) =>
      h(
        NButton,
        { size: "tiny", quaternary: true, title: "关闭连接", onClick: () => void closeConn(c.id) },
        { icon: () => h(X, { size: 14 }) },
      ),
  },
];

// -------------------------------------------------------------- polling ----
function tick() {
  if (notRunning.value) void kernel.refresh();
  if (tab.value === "proxies") void loadProxies();
  else if (tab.value === "conns") void loadConns();
}

watch(tab, (t) => {
  if (t === "rules") void loadRules();
  tick();
});
watch(
  () => service.connected,
  (c) => c && tick(),
);

onMounted(() => {
  void kernel.refresh();
  void loadProxies();
  timer = window.setInterval(tick, 3000);
});
onUnmounted(() => window.clearInterval(timer));
</script>

<template>
  <div>
    <PageHeader title="代理" description="内置内核（mihomo）的策略组、节点、规则与连接。直连流量会交给 VeNet 按连接并线。">
      <NRadioGroup
        size="small"
        :value="kernel.mode"
        :disabled="!service.connected || kernel.switching"
        @update:value="(m: ProxyMode) => setMode(m)"
      >
        <NRadioButton value="rule">规则</NRadioButton>
        <NRadioButton value="global">全局</NRadioButton>
        <NRadioButton value="direct">直连</NRadioButton>
      </NRadioGroup>
      <NButton size="small" quaternary :disabled="!service.connected" :loading="loading" @click="tick">
        <template #icon><RefreshCw :size="14" /></template>
        刷新
      </NButton>
    </PageHeader>
    <ServiceCallout />

    <template v-if="service.connected && notRunning">
      <EmptyState
        v-if="idleReason === 'mode'"
        :icon="Globe"
        title="内置内核未启用"
        :description="`当前接管模式是「${MODE_TEXT[takeover.status?.mode ?? 'system']}」。切换到「内置内核」后，即使不打开接管，这里也会显示订阅的节点，可以测速和选择。`"
      >
        <NButton size="small" type="primary" @click="useBuiltin">切换到内置内核</NButton>
      </EmptyState>
      <EmptyState
        v-else-if="idleReason === 'profile'"
        :icon="Globe"
        title="还没有订阅"
        description="在“设置 → 内置内核”中添加订阅链接或粘贴配置后，这里会显示策略组和节点。"
      >
        <RouterLink to="/settings"><NButton size="small" type="primary">去添加订阅</NButton></RouterLink>
      </EmptyState>
      <NAlert v-else-if="startProblem" type="error" :bordered="false" class="block" title="内置内核没有启动">
        {{ startProblem }}
      </NAlert>
      <EmptyState v-else :icon="Globe" title="内置内核正在启动…" description="几秒后会自动显示节点。" />
    </template>
    <NAlert v-else-if="error && service.connected" type="error" :bordered="false" class="block">{{ error }}</NAlert>

    <NTabs v-if="service.connected && !notRunning" v-model:value="tab" type="line" animated>
      <!-- Proxies -->
      <NTabPane name="proxies" tab="代理">
        <div v-if="takeover.status?.kernel_standby" class="muted note">
          当前未接管：内置内核在待机，只为这里的节点选择和测速运行，系统设置没有改动。选择会被记住，打开接管后生效。
        </div>
        <div v-if="view && kernel.mode === 'direct'" class="muted note">直连模式：所有流量直连（经 VeNet 并线），下面的选择暂不生效。</div>
        <div v-else-if="view && kernel.mode === 'global'" class="muted note">全局模式：所有流量走 GLOBAL 组当前选择的节点。</div>
        <div v-if="view && !view.groups.length" class="muted note">当前订阅没有策略组。</div>
        <section v-for="g in view?.groups ?? []" :key="g.name" class="card group">
          <div class="g-head" @click="collapsed[g.name] = !collapsed[g.name]">
            <component :is="collapsed[g.name] ? ChevronRight : ChevronDown" :size="16" class="chev" />
            <span class="g-name">{{ g.name }}</span>
            <NTag size="tiny" :bordered="false">{{ g.type }}</NTag>
            <span class="muted g-now">{{ g.now ? memberLabel(g.now) : "" }}</span>
            <span class="muted small">{{ g.members.length }} 项</span>
            <NButton
              size="tiny"
              quaternary
              :loading="testing[`group:${g.name}`]"
              title="测试本组全部节点的延迟"
              @click.stop="testGroup(g)"
            >
              <template #icon><Gauge :size="14" /></template>
              测速
            </NButton>
          </div>
          <div v-if="!collapsed[g.name]" class="members">
            <div
              v-for="m in g.members"
              :key="m.name"
              class="member"
              :class="{ active: g.now === m.name, clickable: g.selectable, busy: selecting === `${g.name}/${m.name}` }"
              :title="g.selectable ? `选择 ${m.name}` : '这个组按延迟自动选择，不能手动选'"
              @click="select(g, m)"
            >
              <div class="m-name">{{ memberLabel(m.name) }}</div>
              <div class="m-meta">
                <span class="muted">{{ m.type }}<template v-if="m.udp"> · UDP</template><template v-if="m.now"> · {{ memberLabel(m.now) }}</template></span>
                <span class="delay" :class="delayClass(delayOf(m))" title="点击单独测速" @click.stop="testOne(m)">
                  {{ testing[m.name] ? "…" : delayText(delayOf(m)) }}
                </span>
              </div>
            </div>
          </div>
        </section>
      </NTabPane>

      <!-- Rules -->
      <NTabPane name="rules" tab="规则">
        <div class="toolbar">
          <NInput v-model:value="ruleQuery" size="small" clearable placeholder="筛选类型、内容或策略" class="search">
            <template #prefix><Search :size="14" /></template>
          </NInput>
          <span class="muted small">共 {{ rules.length }} 条，按顺序从上往下匹配</span>
        </div>
        <NAlert v-if="rulesError" type="error" :bordered="false" class="block">{{ rulesError }}</NAlert>
        <NDataTable
          size="small"
          :columns="ruleColumns"
          :data="ruleRows"
          :row-key="(r: PanelRule & { index: number }) => r.index"
          virtual-scroll
          :max-height="560"
          :bordered="false"
        />
      </NTabPane>

      <!-- Connections -->
      <NTabPane name="conns" tab="内核连接">
        <div class="toolbar">
          <NInput v-model:value="connQuery" size="small" clearable placeholder="筛选目标、进程、规则或节点" class="search">
            <template #prefix><Search :size="14" /></template>
          </NInput>
          <span class="muted small">
            {{ conns.length }} 个连接 · 累计 ↑ {{ formatBytes(totals.up) }} ↓ {{ formatBytes(totals.down) }}
          </span>
          <NPopconfirm positive-text="全部关闭" negative-text="取消" @positive-click="closeConn()">
            <template #trigger>
              <NButton size="small" quaternary type="error" :disabled="!conns.length">全部关闭</NButton>
            </template>
            关闭内置内核当前的全部连接？正在进行的下载和通话会中断。
          </NPopconfirm>
        </div>
        <NAlert v-if="connsError" type="error" :bordered="false" class="block">{{ connsError }}</NAlert>
        <NDataTable
          size="small"
          :columns="connColumns"
          :data="connRows"
          :row-key="(c: PanelConn) => c.id"
          virtual-scroll
          :max-height="560"
          :bordered="false"
        />
      </NTabPane>
    </NTabs>
  </div>
</template>

<style scoped>
.block {
  margin-bottom: 14px;
}
.note {
  font-size: 12.5px;
  margin: 4px 0 10px;
}
.small {
  font-size: 12px;
}
.group {
  padding: 10px 14px;
  margin-bottom: 12px;
}
.g-head {
  display: flex;
  align-items: center;
  gap: 8px;
  cursor: pointer;
  user-select: none;
}
.chev {
  color: var(--text-3);
}
.g-name {
  font-weight: 600;
  font-size: 14px;
}
.g-now {
  flex: 1;
  min-width: 0;
  font-size: 12.5px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.members {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
  gap: 8px;
  margin-top: 10px;
}
.member {
  padding: 8px 10px;
  border-radius: 8px;
  border: 1px solid var(--border);
  background: var(--surface);
  min-width: 0;
  transition: border-color 0.15s;
}
.member.clickable {
  cursor: pointer;
}
.member.clickable:hover {
  border-color: color-mix(in srgb, var(--accent) 50%, var(--border));
}
.member.active {
  border-color: var(--accent);
  background: color-mix(in srgb, var(--accent) 10%, var(--surface));
}
.member.busy {
  opacity: 0.6;
}
.m-name {
  font-size: 13px;
  font-weight: 550;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.m-meta {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 6px;
  margin-top: 3px;
  font-size: 11.5px;
}
.m-meta .muted {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.delay {
  flex-shrink: 0;
  cursor: pointer;
  font-variant-numeric: tabular-nums;
}
.delay.good {
  color: var(--ok);
}
.delay.mid {
  color: var(--warn);
}
.delay.bad {
  color: var(--err);
}
.delay.none {
  color: var(--text-3);
}
.toolbar {
  display: flex;
  align-items: center;
  gap: 12px;
  margin: 4px 0 10px;
  flex-wrap: wrap;
}
.search {
  width: 280px;
}
:deep(.net) {
  font-size: 10.5px;
  color: var(--text-3);
}
</style>
