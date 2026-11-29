<script setup lang="ts">
// Bundled mihomo ("内置内核") settings. Subscriptions, rule edits and the
// global extension live on the 订阅 page; DNS is edited in DnsEditor.
import { computed, onMounted, onUnmounted, reactive, ref, watch } from "vue";
import { NAlert, NButton, NInputNumber, NRadioButton, NRadioGroup, NSwitch, NTag, useMessage } from "naive-ui";
import { RouterLink } from "vue-router";
import DnsEditor from "@/components/kernel/DnsEditor.vue";
import { useServiceStore } from "@/stores/service";
import { useTakeoverStore } from "@/stores/takeover";
import type { DnsOverride, KernelSettings, KernelView } from "@/api/types";
import { errorMessage, formatUptime } from "@/utils/format";

const service = useServiceStore();
const takeover = useTakeoverStore();
const message = useMessage();

const view = ref<KernelView | null>(null);
const loadError = ref<string | null>(null);
const busy = ref<string | null>(null);
const dnsOpen = ref(false);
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
const form = reactive({
  mixed_port: 7890,
  allow_lan: false,
  tun: false,
  bond_direct: true,
  bond_nodes: false,
});
const loadedSettings = ref("");
const formKey = () => JSON.stringify(form);
const dirty = computed(() => loadedSettings.value !== "" && formKey() !== loadedSettings.value);

function accept(v: KernelView) {
  const wasDirty = dirty.value;
  view.value = v;
  // Don't overwrite what the user is editing during background refreshes.
  if (!wasDirty) {
    Object.assign(form, {
      mixed_port: v.mixed_port,
      allow_lan: v.allow_lan,
      tun: v.tun,
      bond_direct: v.bond_direct,
      bond_nodes: v.bond_nodes,
    });
    loadedSettings.value = formKey();
  }
}

/** Saved settings with `patch` applied; the mode is switched live elsewhere. */
function settings(patch: Partial<KernelSettings> = {}): KernelSettings | null {
  const v = view.value;
  if (!v) return null;
  return { mode: v.mode, dns: v.dns, ...form, ...patch };
}

async function apply(key: string, s: KernelSettings | null, ok: string): Promise<boolean> {
  const c = service.client;
  if (!c || !s) return false;
  busy.value = key;
  try {
    const v = await c.setKernelSettings(s);
    loadedSettings.value = "";
    accept(v);
    message.success(ok);
    void takeover.refresh();
    return true;
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
    return false;
  } finally {
    busy.value = null;
  }
}

const running = () => isBuiltin.value && (takeover.on || takeover.status?.kernel_standby);

function save() {
  void apply("save", settings(), running() ? "已保存，内置内核已按新设置重启" : "已保存");
}

async function saveDns(dns: DnsOverride) {
  // Only the DNS part changes; other unsaved edits in the form stay unsaved.
  const v = view.value;
  if (!v) return;
  const s: KernelSettings = {
    mode: v.mode,
    dns,
    mixed_port: v.mixed_port,
    allow_lan: v.allow_lan,
    tun: v.tun,
    bond_direct: v.bond_direct,
    bond_nodes: v.bond_nodes,
  };
  if (await apply("dns", s, dns.enabled ? "DNS 覆写已保存并应用" : "已改用订阅自带的 DNS 设置")) dnsOpen.value = false;
}

function reset() {
  loadedSettings.value = "";
  if (view.value) accept(view.value);
}

const dnsSummary = computed(() => {
  const d = view.value?.dns;
  if (!d) return "—";
  if (!d.enabled) return "未启用，使用订阅自带的 DNS 设置";
  const parts = [d.enhanced_mode, `${d.nameservers.length} 个域名服务器`];
  if (d.fallback.length) parts.push(`${d.fallback.length} 个回退`);
  if (d.nameserver_policy.length) parts.push(`${d.nameserver_policy.length} 条策略`);
  if (d.hosts.length) parts.push(`${d.hosts.length} 条 Hosts`);
  return parts.join(" · ");
});

const statusTag = computed(() => {
  const st = view.value?.status;
  if (!st) return { type: "default" as const, text: "—" };
  if (!st.exe_found) return { type: "error" as const, text: "找不到 mihomo.exe" };
  if (st.running) return { type: "success" as const, text: takeover.status?.kernel_standby ? `待机 · PID ${st.pid}` : `运行中 · PID ${st.pid}` };
  return { type: "default" as const, text: "未运行" };
});

const activeName = computed(() => view.value?.profiles.find((p) => p.id === view.value?.active)?.name ?? null);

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
      当前不是内置内核模式。可以先在“订阅”页添加订阅、在这里调整设置，再在上方“接管网络”中切换到「内置内核」。
    </NAlert>
    <div v-if="view?.status.running && view.status.uptime_secs != null" class="muted small line">
      已运行 {{ formatUptime(view.status.uptime_secs) }}
      <template v-if="view.status.recent_restarts">· 两分钟内意外重启 {{ view.status.recent_restarts }} 次</template>
    </div>
    <div v-else-if="view?.status.last_exit" class="muted small line">上次退出：{{ view.status.last_exit }}</div>

    <div class="form">
      <span class="label">订阅</span>
      <div class="field">
        <span>{{ activeName ?? "未选择（所有流量直连并线）" }}</span>
        <RouterLink to="/subscriptions"><NButton size="tiny" quaternary type="primary">管理订阅、规则与扩展</NButton></RouterLink>
      </div>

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
        <span class="muted small">{{
          form.allow_lan ? `允许局域网内其他设备通过本机 IP:${form.mixed_port} 使用代理（无密码，仅在可信网络开启；待机时不开放）` : "只允许本机使用"
        }}</span>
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
      <div class="field">
        <span class="muted small">{{ dnsSummary }}</span>
        <NButton size="tiny" quaternary type="primary" :disabled="!view || !service.connected" @click="dnsOpen = true">设置</NButton>
      </div>
    </div>
    <div class="buttons">
      <NButton size="small" type="primary" :disabled="!dirty || !service.connected" :loading="busy === 'save'" @click="save">保存设置</NButton>
      <NButton size="small" quaternary :disabled="!dirty" @click="reset">撤销修改</NButton>
    </div>

    <DnsEditor
      v-if="view"
      :show="dnsOpen"
      :value="view.dns"
      :saving="busy === 'dns'"
      @close="dnsOpen = false"
      @save="saveDns"
    />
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
.form {
  display: grid;
  grid-template-columns: 88px 1fr;
  gap: 12px 16px;
  align-items: center;
  font-size: 13px;
  margin-top: 8px;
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
.buttons {
  display: flex;
  gap: 8px;
  margin-top: 16px;
}
@media (max-width: 720px) {
  .form {
    grid-template-columns: 1fr;
  }
}
</style>
