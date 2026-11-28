<script setup lang="ts">
import { computed } from "vue";
import { useRouter } from "vue-router";
import { NButton } from "naive-ui";
import { ArrowDown, ArrowUp, Cable, Network } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import StatusDot from "@/components/StatusDot.vue";
import { useServiceStore } from "@/stores/service";
import { useAdaptersPolling } from "@/stores/adapters";
import { formatUptime } from "@/utils/format";
import { KIND_ICON, KIND_LABEL } from "@/utils/adapters";

const service = useServiceStore();
const adapters = useAdaptersPolling();
const router = useRouter();

const registered = computed(() => adapters.view?.registered ?? []);

// Traffic figures come with the scheduler (M1); until then show "—" instead of made-up numbers.
const tiles = computed(() => [
  { label: "下载速率", icon: ArrowDown, value: "—" },
  { label: "上传速率", icon: ArrowUp, value: "—" },
  { label: "活跃连接", icon: Cable, value: "—" },
  {
    label: "在线线路",
    icon: Network,
    value: adapters.view ? `${adapters.onlineRegistered.length} / ${registered.value.length}` : "—",
  },
]);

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
    <PageHeader title="概览" description="两条线路的实时状态与总体流量" />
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
          <h2 class="card-title">线路</h2>
          <NButton v-if="registered.length" size="tiny" quaternary @click="router.push('/adapters')">管理</NButton>
        </div>
        <div v-if="registered.length" class="lines">
          <div v-for="r in registered" :key="r.id" class="line">
            <component :is="KIND_ICON[r.kind]" :size="16" :stroke-width="1.8" class="line-icon" />
            <span class="line-name">{{ r.current?.name ?? r.display_name }}</span>
            <span class="muted line-kind">{{ KIND_LABEL[r.kind] }}</span>
            <StatusDot :tone="r.current?.up ? 'ok' : 'idle'" />
            <span class="line-state">{{ r.current?.up ? "在线" : "离线" }}</span>
          </div>
          <div class="muted lines-note">实时速率曲线将在调度器（M1）接入后显示。</div>
        </div>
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
  grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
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
  margin-bottom: 6px;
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
.lines {
  margin-top: 10px;
}
.line {
  display: grid;
  grid-template-columns: 20px auto 1fr auto auto;
  align-items: center;
  gap: 10px;
  padding: 10px 2px;
  border-bottom: 1px solid var(--border);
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
}
.line-state {
  font-size: 12px;
  color: var(--text-2);
}
.lines-note {
  margin-top: 14px;
  font-size: 12px;
}
.placeholder {
  padding: 40px 0;
  text-align: center;
}

@media (max-width: 1000px) {
  .tiles {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
  .grid {
    grid-template-columns: 1fr;
  }
}
</style>
