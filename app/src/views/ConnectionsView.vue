<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, shallowRef } from "vue";
import { NDataTable, NInput, NSelect, type DataTableColumns } from "naive-ui";
import { ArrowLeftRight, Search } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import { useServiceStore } from "@/stores/service";
import type { ConnView } from "@/api/types";
import { errorMessage, formatBytes, formatDuration } from "@/utils/format";

const service = useServiceStore();
const rows = shallowRef<ConnView[]>([]);
const error = ref<string | null>(null);
const query = ref("");
const exit = ref("");
const now = ref(Date.now());
let timer: number | undefined;

async function load() {
  now.value = Date.now();
  const c = service.client;
  if (!c) {
    rows.value = [];
    return;
  }
  try {
    rows.value = await c.connections();
    error.value = null;
  } catch (e) {
    error.value = errorMessage(e);
  }
}

onMounted(() => {
  void load();
  timer = window.setInterval(() => void load(), 1000);
});
onUnmounted(() => window.clearInterval(timer));

const exitOptions = computed(() => {
  const names = new Map(rows.value.map((r) => [r.outbound_id, r.outbound_name]));
  return [{ label: "全部出口", value: "" }, ...[...names].map(([v, l]) => ({ label: l, value: v }))];
});

const visible = computed(() => {
  const q = query.value.trim().toLowerCase();
  return rows.value.filter(
    (r) => (!exit.value || r.outbound_id === exit.value) && (!q || r.target.toLowerCase().includes(q) || r.remote.includes(q)),
  );
});

const columns = computed<DataTableColumns<ConnView>>(() => [
  { title: "目标", key: "target", ellipsis: { tooltip: true }, minWidth: 220 },
  { title: "出口网卡", key: "outbound_name", width: 130 },
  { title: "远端地址", key: "remote", width: 170, ellipsis: { tooltip: true } },
  { title: "上传", key: "up", width: 96, align: "right", render: (r) => formatBytes(r.up), sorter: (a, b) => a.up - b.up },
  { title: "下载", key: "down", width: 96, align: "right", render: (r) => formatBytes(r.down), sorter: (a, b) => a.down - b.down },
  { title: "时长", key: "started_ms", width: 110, align: "right", render: (r) => formatDuration(now.value - r.started_ms) },
]);
</script>

<template>
  <div>
    <PageHeader title="连接" :description="`经过 VeNet 的活跃连接：目标、选中的出口网卡和流量（${rows.length} 个）`" />
    <ServiceCallout />

    <div class="toolbar">
      <NInput v-model:value="query" size="small" clearable placeholder="搜索目标或地址" class="search">
        <template #prefix><Search :size="14" /></template>
      </NInput>
      <NSelect v-model:value="exit" size="small" :options="exitOptions" class="exit" />
      <span v-if="error" class="err">{{ error }}</span>
    </div>

    <div class="card table-card">
      <NDataTable
        :columns="columns"
        :data="visible"
        :row-key="(r: ConnView) => r.id"
        :bordered="false"
        size="small"
        :max-height="'calc(100vh - 290px)'"
        virtual-scroll
      >
        <template #empty>
          <EmptyState
            :icon="ArrowLeftRight"
            title="暂无连接"
            description="在设置中开启 SOCKS5 入口，并让浏览器或下载工具使用它，连接就会显示在这里。"
          />
        </template>
      </NDataTable>
    </div>
  </div>
</template>

<style scoped>
.toolbar {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-bottom: 12px;
}
.search {
  max-width: 280px;
}
.exit {
  width: 160px;
}
.err {
  font-size: 12.5px;
  color: var(--err);
}
.table-card {
  overflow: hidden;
  padding: 4px 4px 0;
}
.table-card :deep(td) {
  font-variant-numeric: tabular-nums;
}
</style>
