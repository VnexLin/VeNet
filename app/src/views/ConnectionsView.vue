<script setup lang="ts">
import { NDataTable, type DataTableColumns } from "naive-ui";
import { ArrowLeftRight } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";

interface ConnRow {
  id: string;
  target: string;
  outbound: string;
  upload: string;
  download: string;
  duration: string;
}

const columns: DataTableColumns<ConnRow> = [
  { title: "目标", key: "target", ellipsis: { tooltip: true } },
  { title: "出口网卡", key: "outbound", width: 140 },
  { title: "上传", key: "upload", width: 100, align: "right" },
  { title: "下载", key: "download", width: 100, align: "right" },
  { title: "时长", key: "duration", width: 100, align: "right" },
];
const rows: ConnRow[] = [];
</script>

<template>
  <div>
    <PageHeader title="连接" description="每个连接的目标、选中的出口网卡和流量" />
    <ServiceCallout />
    <div class="card table-card">
      <NDataTable :columns="columns" :data="rows" :bordered="false" size="small">
        <template #empty>
          <EmptyState
            :icon="ArrowLeftRight"
            title="暂无连接"
            description="SOCKS5 入口和调度器在 M1 接入后，经过 VeNet 的连接会实时显示在这里。"
          />
        </template>
      </NDataTable>
    </div>
  </div>
</template>

<style scoped>
.table-card {
  overflow: hidden;
  padding: 4px 4px 0;
}
</style>
