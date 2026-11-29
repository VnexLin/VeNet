<script setup lang="ts">
import { computed } from "vue";
import { useRouter } from "vue-router";
import { NButton } from "naive-ui";
import { ArrowDown, ArrowUp, Cable, Network } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import StatusDot from "@/components/StatusDot.vue";
import RateChart from "@/components/RateChart.vue";
import { useServiceStore } from "@/stores/service";
import { useAdaptersPolling } from "@/stores/adapters";
import { useStatsStore } from "@/stores/stats";
import { formatBytes, formatRate, formatUptime } from "@/utils/format";
import { KIND_ICON, KIND_LABEL } from "@/utils/adapters";

const service = useServiceStore();
const adapters = useAdaptersPolling();
const stats = useStatsStore();
const router = useRouter();

const registered = computed(() => adapters.view?.registered ?? []);
const rateOf = (id: string) => stats.latest?.outbounds.find((o) => o.id === id);
const direct = computed(() => rateOf("direct"));
/** Online adapters whose reachability probe fails are shown as "无法出网". */
function lineState(r: { id: string; current?: { up: boolean } | null }) {
  if (!r.current?.up) return { tone: "idle" as const, text: "离线" };
  if (rateOf(r.id)?.healthy === false) return { tone: "warn" as const, text: "无法出网" };
  return { tone: "ok" as const, text: "在线" };
}

const tiles = computed(() => {
  const s = stats.latest;
  const live = service.connected && s;
  return [
    { label: "下载速率", icon: ArrowDown, value: live ? formatRate(s.down_bps) : "—" },
    { label: "上传速率", icon: ArrowUp, value: live ? formatRate(s.up_bps) : "—" },
    { label: "活跃连接", icon: Cable, value: live ? String(s.active) : "—" },
    {
      label: "在线线路",
      icon: Network,
      value: adapters.view ? `${adapters.onlineRegistered.length} / ${registered.value.length}` : "—",
    },
  ];
});

const core = computed(() => {
  const h = service.health;
  if (!h) return [];
  return [
    { k: "版本", v: h.version },
    { k: "运行方式", v: h.mode === "service" ? "Windows 服务" : "控制台（调试）" },
    { k: "已运行", v: formatUptime(h.uptime_secs) },
    { k: "进程 ID", v: String(h.pid) },
    { k: "管理员权限", v: h.elevated ? "是" : "否" },
  ];
});
</script>

<template>
  <div>
    <PageHeader title="概览" description="各条线路的实时状态与总体流量" />
    <ServiceCallout />

    <section class="tiles">
      <div v-for="t in tiles" :key="t.label" class="tile card">
        <div class="tile-label">
          <component :is="t.icon" :size="15" :stroke-width="2" />
          {{ t.label }}
        </div>
        <div class="tile-value">{{ t.value }}</div>
      </div>
    </section>

    <section class="grid">
      <div class="card panel">
        <div class="panel-head">
          <h2 class="card-title">线路下载速率 <span class="muted sub">近 60 秒</span></h2>
          <NButton v-if="registered.length" size="tiny" quaternary @click="router.push('/adapters')">管理网卡</NButton>
        </div>
        <template v-if="registered.length">
          <RateChart v-if="service.connected" />
          <div class="lines">
            <div v-for="r in registered" :key="r.id" class="line">
              <component :is="KIND_ICON[r.kind]" :size="16" :stroke-width="1.8" class="line-icon" />
              <span class="line-name">{{ r.current?.name ?? r.display_name }}</span>
              <span class="muted line-kind">{{ KIND_LABEL[r.kind] }}</span>
              <span class="line-rate">
                <ArrowDown :size="12" /> {{ formatRate(rateOf(r.id)?.down_bps ?? 0) }}
                <ArrowUp :size="12" /> {{ formatRate(rateOf(r.id)?.up_bps ?? 0) }}
              </span>
              <span class="muted line-total">{{ rateOf(r.id)?.active ?? 0 }} 个连接 · 共 {{ formatBytes((rateOf(r.id)?.down_total ?? 0) + (rateOf(r.id)?.up_total ?? 0)) }}</span>
              <span class="line-state">
                <StatusDot :tone="lineState(r).tone" />
                {{ lineState(r).text }}
              </span>
            </div>
            <div v-if="direct" class="line">
              <Network :size="16" :stroke-width="1.8" class="line-icon muted" />
              <span class="line-name">系统默认路由</span>
              <span class="muted line-kind">没有可用出口或本地地址时使用</span>
              <span class="line-rate">
                <ArrowDown :size="12" /> {{ formatRate(direct.down_bps) }}
                <ArrowUp :size="12" /> {{ formatRate(direct.up_bps) }}
              </span>
              <span class="muted line-total">{{ direct.active }} 个连接</span>
              <span />
            </div>
          </div>
        </template>
        <EmptyState
          v-else
          :icon="Network"
          title="还没有注册网卡"
          description="注册 WLAN 和手机 USB 共享网卡后，这里会显示每条线路的实时速率曲线。"
        >
          <NButton secondary @click="router.push('/adapters')">前往网卡</NButton>
        </EmptyState>
      </div>

      <div class="card panel">
        <div class="panel-head"><h2 class="card-title">内核</h2></div>
        <dl v-if="core.length" class="kv">
          <template v-for="row in core" :key="row.k">
            <dt>{{ row.k }}</dt>
            <dd class="selectable">{{ row.v }}</dd>
          </template>
        </dl>
        <div v-else class="muted placeholder">未连接</div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.tiles {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 14px;
  margin-bottom: 14px;
}
.tile {
  padding: 16px 18px;
}
.tile-label {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  color: var(--text-2);
}
.tile-value {
  margin-top: 10px;
  font-size: 24px;
  font-weight: 650;
  font-variant-numeric: tabular-nums;
}

.grid {
  display: grid;
  grid-template-columns: minmax(0, 2.2fr) minmax(0, 1fr);
  gap: 14px;
}
.panel {
  padding: 16px 18px;
  min-height: 240px;
}
.panel-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 10px;
}
.sub {
  font-size: 12px;
  font-weight: 400;
  margin-left: 6px;
}

.lines {
  margin-top: 8px;
}
.line {
  display: grid;
  grid-template-columns: 20px auto minmax(0, 1fr) auto auto auto;
  align-items: center;
  gap: 12px;
  padding: 10px 2px;
  border-top: 1px solid var(--border);
  font-size: 13px;
}
.line-icon {
  color: var(--accent);
}
.line-name {
  font-weight: 600;
}
.line-kind {
  font-size: 12px;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.line-rate {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  font-variant-numeric: tabular-nums;
}
.line-total {
  font-size: 12px;
}
.line-state {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  color: var(--text-2);
}

.kv {
  display: grid;
  grid-template-columns: auto 1fr;
  gap: 10px 16px;
  margin: 12px 0 0;
  font-size: 13px;
}
dt {
  color: var(--text-3);
}
dd {
  margin: 0;
  text-align: right;
  font-variant-numeric: tabular-nums;
}
.placeholder {
  padding: 40px 0;
  text-align: center;
}

@media (max-width: 1100px) {
  .tiles {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .grid {
    grid-template-columns: 1fr;
  }
}
</style>
