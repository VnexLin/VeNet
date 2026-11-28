<script setup lang="ts">
import { computed, h, ref } from "vue";
import {
  NAlert,
  NButton,
  NCheckbox,
  NCollapse,
  NCollapseItem,
  NInputNumber,
  NSpace,
  NTag,
  useDialog,
  useMessage,
} from "naive-ui";
import { FileCode2, Network, RefreshCw, Route } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import ProbeBadge from "@/components/ProbeBadge.vue";
import MihomoDrawer from "@/components/MihomoDrawer.vue";
import { useServiceStore } from "@/stores/service";
import { useAdaptersPolling } from "@/stores/adapters";
import type { ActionResult, AdapterEntry, RegisteredEntry } from "@/api/types";
import { KIND_ICON, KIND_LABEL, formatMetric, formatSpeed } from "@/utils/adapters";
import { errorMessage } from "@/utils/format";

const service = useServiceStore();
const store = useAdaptersPolling();
const dialog = useDialog();
const message = useMessage();
const showMihomo = ref(false);
const busyId = ref<string | null>(null);

const view = computed(() => store.view);
const candidates = computed(() => view.value?.adapters.filter((a) => !a.registered_id && !a.block_reason) ?? []);
const blocked = computed(() => view.value?.adapters.filter((a) => !a.registered_id && a.block_reason) ?? []);

const defaultRoute = computed(() => {
  const r = view.value?.default_route;
  if (!r) return null;
  const a = view.value?.adapters.find((x) => x.if_index === r.if_index);
  return { ...r, adapter: a };
});

function v4(a: { ipv4: { addr: string; prefix: number }[] }) {
  return a.ipv4.filter((x) => !x.addr.startsWith("169.254.")).map((x) => `${x.addr}/${x.prefix}`).join("、") || "—";
}

function report(r: ActionResult) {
  const detail = r.details.length ? `：${r.details.join("；")}` : "";
  message.success(`${r.message}${detail}`, { duration: 6000 });
}

async function guarded(id: string, fn: () => Promise<ActionResult>) {
  busyId.value = id;
  try {
    report(await fn());
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    busyId.value = null;
  }
}

function openRegister(a: AdapterEntry) {
  const canMetric = !!view.value?.can_change_metric;
  const manage = ref(canMetric && a.kind === "usb_tether");
  const target = ref(500);
  dialog.create({
    title: `注册 ${a.name}`,
    style: "width: 480px",
    content: () =>
      h(NSpace, { vertical: true, size: 12 }, () => [
        h("div", { class: "dlg-desc" }, a.description),
        !a.recommended &&
          h(NAlert, { type: "warning", bordered: false, title: "这张网卡当前不满足推荐条件" }, () => a.reasons.join("；")),
        h(
          NCheckbox,
          {
            checked: manage.value,
            disabled: !canMetric,
            "onUpdate:checked": (v: boolean) => (manage.value = v),
          },
          () => "调高跃点数，让系统默认路由继续走其他网卡",
        ),
        manage.value &&
          h("div", { class: "dlg-row" }, [
            h("span", "跃点数"),
            h(NInputNumber, {
              value: target.value,
              min: 1,
              max: 9999,
              size: "small",
              style: "width: 120px",
              "onUpdate:value": (v: number | null) => (target.value = v ?? 500),
            }),
            h("span", { class: "muted" }, `当前 ${formatMetric(a.metric_v4)}`),
          ]),
        h(
          "div",
          { class: "dlg-note" },
          canMetric
            ? "手机 USB 共享插上后，Windows 常会把默认路由切到它，导致整机走手机流量。调高跃点数可以避免；取消注册或卸载服务时会恢复原值。"
            : "当前内核没有管理员权限（控制台调试模式），只能注册，不能调整跃点数。",
        ),
      ]),
    positiveText: "注册",
    negativeText: "取消",
    onPositiveClick: () => {
      void guarded(a.guid, () => store.register(a.guid, manage.value, target.value));
    },
  });
}

function openUnregister(r: RegisteredEntry) {
  const changes = r.metric_changes;
  dialog.warning({
    title: `取消注册 ${r.display_name}`,
    content: () =>
      h("div", { class: "dlg-note" }, [
        h("div", "这张网卡将不再参与并线。"),
        changes.length
          ? h(
              "ul",
              { class: "dlg-list" },
              changes.map((c) =>
                h("li", `${c.name} ${c.family === "v4" ? "IPv4" : "IPv6"} 跃点数恢复为 ${formatMetric(c.original)}`),
              ),
            )
          : h("div", { class: "muted" }, "VeNet 没有修改过它的跃点数。"),
      ]),
    positiveText: "取消注册",
    negativeText: "返回",
    onPositiveClick: () => {
      void guarded(r.id, () => store.unregister(r.id));
    },
  });
}
</script>

<template>
  <div>
    <PageHeader title="网卡" description="选择参与并线的物理网卡。注册和取消注册都需要你手动确认；取消注册时会恢复原来的跃点数。">
      <NButton size="small" quaternary :disabled="!service.connected" :loading="store.loading" @click="store.refresh()">
        <template #icon><RefreshCw :size="14" /></template>
        刷新
      </NButton>
      <NButton size="small" secondary :disabled="!view?.registered.length" @click="showMihomo = true">
        <template #icon><FileCode2 :size="14" /></template>
        生成 Mihomo 配置
      </NButton>
    </PageHeader>
    <ServiceCallout />

    <NAlert v-if="store.error && service.connected" type="error" :bordered="false" class="block">{{ store.error }}</NAlert>

    <template v-if="view">
      <!-- System default route -->
      <div v-if="defaultRoute" class="route card">
        <Route :size="16" :stroke-width="1.8" />
        <span>系统默认出口：</span>
        <strong>{{ defaultRoute.name ?? `接口 ${defaultRoute.if_index}` }}</strong>
        <NTag v-if="defaultRoute.adapter?.kind === 'virtual'" size="small" :bordered="false">虚拟网卡（如代理 TUN）</NTag>
        <NTag v-else-if="defaultRoute.adapter?.kind === 'usb_tether'" size="small" type="warning" :bordered="false">
          手机 USB 共享
        </NTag>
        <span class="muted route-hint">VeNet 出站会绑定网卡，不受默认出口影响。</span>
      </div>
      <NAlert
        v-if="defaultRoute?.adapter?.kind === 'usb_tether'"
        type="warning"
        :bordered="false"
        class="block"
        title="整机默认流量正在走手机 USB 共享"
      >
        注册这张网卡并勾选“调高跃点数”，可让系统默认出口回到 WLAN。
      </NAlert>
      <NAlert v-if="!view.can_change_metric" type="info" :bordered="false" class="block">
        内核以控制台模式运行且没有管理员权限：可以注册网卡，但不能调整跃点数。安装服务后即可使用全部功能。
      </NAlert>
      <NAlert v-if="view.pending_restores.length" type="warning" :bordered="false" class="block" title="有跃点数等待恢复">
        <div v-for="c in view.pending_restores" :key="c.guid + c.family">
          {{ c.name }} {{ c.family === "v4" ? "IPv4" : "IPv6" }} → {{ formatMetric(c.original) }}（网卡重新连接后自动恢复）
        </div>
      </NAlert>

      <!-- Registered -->
      <h2 class="section-title">已注册 <span class="count">{{ view.registered.length }}</span></h2>
      <div v-if="view.registered.length" class="grid">
        <div v-for="r in view.registered" :key="r.id" class="card item" :class="{ offline: !r.current?.up }">
          <div class="item-head">
            <div class="kind-icon"><component :is="KIND_ICON[r.kind]" :size="18" :stroke-width="1.8" /></div>
            <div class="title-block">
              <div class="title">
                {{ r.current?.name ?? r.display_name }}
                <NTag size="small" :type="r.current?.up ? 'success' : 'default'" :bordered="false">
                  {{ r.current ? (r.current.up ? "在线" : "未连接") : "未插入" }}
                </NTag>
              </div>
              <div class="sub">{{ KIND_LABEL[r.kind] }} · {{ r.description }}</div>
            </div>
          </div>
          <dl class="kv">
            <dt>IPv4</dt>
            <dd class="selectable">{{ r.current ? v4(r.current) : "—" }}</dd>
            <dt>跃点数</dt>
            <dd>
              {{ formatMetric(r.current?.metric_v4) }}
              <span v-if="r.manage_metric" class="muted">（VeNet 管理，目标 {{ r.target_metric }}）</span>
            </dd>
            <dt>出网检测</dt>
            <dd>
              <ProbeBadge
                v-if="r.current?.up"
                :state="store.probes[r.current.guid]"
                @probe="store.probe(r.current.guid)"
              />
              <span v-else class="muted">—</span>
            </dd>
          </dl>
          <div class="actions">
            <NButton size="small" quaternary type="error" :loading="busyId === r.id" @click="openUnregister(r)">
              取消注册
            </NButton>
          </div>
        </div>
      </div>
      <div v-else class="card">
        <EmptyState :icon="Network" title="还没有注册网卡" description="从下面的可用网卡中选择校园网 WLAN 和手机 USB 共享网卡进行注册。" />
      </div>

      <!-- Candidates -->
      <h2 class="section-title">可用网卡 <span class="count">{{ candidates.length }}</span></h2>
      <div v-if="candidates.length" class="grid">
        <div v-for="a in candidates" :key="a.guid" class="card item" :class="{ offline: !a.up }">
          <div class="item-head">
            <div class="kind-icon"><component :is="KIND_ICON[a.kind]" :size="18" :stroke-width="1.8" /></div>
            <div class="title-block">
              <div class="title">
                {{ a.name }}
                <NTag v-if="a.recommended" size="small" type="success" :bordered="false">推荐</NTag>
                <NTag v-else size="small" :bordered="false">{{ a.up ? "条件不足" : "未连接" }}</NTag>
              </div>
              <div class="sub">{{ KIND_LABEL[a.kind] }} · {{ a.description }}</div>
            </div>
          </div>
          <dl class="kv">
            <dt>IPv4</dt>
            <dd class="selectable">{{ v4(a) }}</dd>
            <dt>网关</dt>
            <dd class="selectable">{{ a.gateways_v4.join("、") || "—" }}</dd>
            <dt>跃点数</dt>
            <dd>{{ formatMetric(a.metric_v4) }}</dd>
            <dt>链路速率</dt>
            <dd>{{ formatSpeed(a.rx_speed_bps) }}</dd>
            <dt>出网检测</dt>
            <dd>
              <ProbeBadge v-if="a.up && a.gateways_v4.length" :state="store.probes[a.guid]" @probe="store.probe(a.guid)" />
              <span v-else class="muted">—</span>
            </dd>
          </dl>
          <div v-if="!a.recommended" class="reasons">{{ a.reasons.join("；") }}</div>
          <div class="actions">
            <NButton size="small" type="primary" :secondary="!a.recommended" :loading="busyId === a.guid" @click="openRegister(a)">
              注册
            </NButton>
          </div>
        </div>
      </div>
      <div v-else class="card">
        <EmptyState
          :icon="Network"
          title="没有可注册的网卡"
          description="插上手机并打开“USB 网络共享”后，它会自动出现在这里。"
        />
      </div>

      <!-- Excluded -->
      <NCollapse v-if="blocked.length" class="excluded">
        <NCollapseItem :title="`已排除的虚拟网卡（${blocked.length}）`" name="blocked">
          <div class="card blocked-list">
            <div v-for="a in blocked" :key="a.guid" class="blocked-row">
              <span class="b-name">{{ a.name }}</span>
              <span class="b-desc muted">{{ a.description }}</span>
              <span class="b-reason">{{ a.block_reason }}</span>
            </div>
          </div>
        </NCollapseItem>
      </NCollapse>
    </template>

    <MihomoDrawer v-model:show="showMihomo" :registered="view?.registered ?? []" />
  </div>
</template>

<style scoped>
.block {
  margin-bottom: 14px;
}
.route {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 12px 16px;
  margin-bottom: 14px;
  font-size: 13px;
  color: var(--text-2);
}
.route strong {
  color: var(--text);
}
.route-hint {
  margin-left: auto;
  font-size: 12px;
}
.section-title {
  font-size: 14px;
  font-weight: 600;
  margin: 22px 0 12px;
  display: flex;
  align-items: center;
  gap: 8px;
}
.count {
  font-size: 12px;
  font-weight: 500;
  color: var(--text-3);
  background: color-mix(in srgb, var(--text) 7%, transparent);
  border-radius: 10px;
  padding: 0 8px;
  line-height: 20px;
}
.grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(320px, 1fr));
  gap: 14px;
}
.item {
  padding: 16px 18px 12px;
  display: flex;
  flex-direction: column;
}
.item.offline {
  opacity: 0.72;
}
.item-head {
  display: flex;
  gap: 12px;
  align-items: flex-start;
}
.kind-icon {
  display: grid;
  place-items: center;
  width: 36px;
  height: 36px;
  border-radius: 10px;
  background: var(--accent-soft);
  color: var(--accent);
  flex-shrink: 0;
}
.title-block {
  min-width: 0;
}
.title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
}
.sub {
  margin-top: 3px;
  font-size: 12px;
  color: var(--text-3);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.kv {
  display: grid;
  grid-template-columns: 68px 1fr;
  gap: 7px 12px;
  margin: 14px 0 0;
  font-size: 13px;
}
dt {
  color: var(--text-3);
}
dd {
  margin: 0;
  min-width: 0;
  overflow-wrap: anywhere;
  display: flex;
  align-items: center;
  gap: 4px;
}
.reasons {
  margin-top: 10px;
  font-size: 12px;
  color: var(--warn);
}
.actions {
  display: flex;
  justify-content: flex-end;
  margin-top: auto;
  padding-top: 10px;
}
.excluded {
  margin-top: 22px;
}
.blocked-list {
  padding: 6px 0;
}
.blocked-row {
  display: grid;
  grid-template-columns: minmax(120px, 200px) minmax(0, 1fr) minmax(0, 1.2fr);
  gap: 12px;
  padding: 7px 16px;
  font-size: 12.5px;
}
.b-name {
  font-weight: 500;
}
.b-desc,
.b-reason {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.b-reason {
  color: var(--text-2);
}
</style>

<style>
/* Dialog content is rendered outside this component's scope. */
.dlg-desc {
  font-size: 12.5px;
  color: var(--text-3);
}
.dlg-row {
  display: flex;
  align-items: center;
  gap: 10px;
  font-size: 13px;
  padding-left: 24px;
}
.dlg-note {
  font-size: 12.5px;
  color: var(--text-2);
  line-height: 1.7;
}
.dlg-list {
  margin: 8px 0 0;
  padding-left: 18px;
}
</style>
