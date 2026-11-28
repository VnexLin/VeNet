<script setup lang="ts">
import { computed, nextTick, ref, watch } from "vue";
import { NButton, NInput, NSelect, NSwitch } from "naive-ui";
import { ScrollText, Search } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
import { useLogsStore } from "@/stores/logs";
import type { LogLevel } from "@/api/types";
import { formatClock } from "@/utils/format";

const logs = useLogsStore();

const RANK: Record<LogLevel, number> = { ERROR: 4, WARN: 3, INFO: 2, DEBUG: 1, TRACE: 0 };
const minLevel = ref<LogLevel>("INFO");
const levelOptions = [
  { label: "全部级别", value: "TRACE" },
  { label: "调试及以上", value: "DEBUG" },
  { label: "信息及以上", value: "INFO" },
  { label: "警告及以上", value: "WARN" },
  { label: "仅错误", value: "ERROR" },
];
const query = ref("");
const follow = ref(true);
const box = ref<HTMLElement | null>(null);

const visible = computed(() => {
  const min = RANK[minLevel.value];
  const q = query.value.trim().toLowerCase();
  return logs.entries.filter(
    (e) => RANK[e.level] >= min && (!q || e.message.toLowerCase().includes(q) || e.target.toLowerCase().includes(q)),
  );
});

watch(
  () => visible.value.length,
  async () => {
    if (!follow.value) return;
    await nextTick();
    box.value?.scrollTo({ top: box.value.scrollHeight });
  },
);
</script>

<template>
  <div class="logs-page">
    <PageHeader title="日志" description="内核的实时日志（最近 2000 条）">
      <NButton size="small" quaternary @click="logs.clearView()">清空显示</NButton>
    </PageHeader>
    <ServiceCallout />

    <div class="toolbar">
      <NInput v-model:value="query" size="small" clearable placeholder="搜索内容或模块" class="search">
        <template #prefix><Search :size="14" /></template>
      </NInput>
      <NSelect v-model:value="minLevel" size="small" :options="levelOptions" class="level" />
      <label class="follow"><NSwitch v-model:value="follow" size="small" /> 自动滚动</label>
    </div>

    <div ref="box" class="card log-box selectable">
      <template v-if="visible.length">
        <div v-for="e in visible" :key="e.seq" class="line" :class="e.level.toLowerCase()">
          <span class="ts">{{ formatClock(e.ts_ms) }}</span>
          <span class="lv">{{ e.level }}</span>
          <span class="tg">{{ e.target }}</span>
          <span class="msg">{{ e.message }}</span>
        </div>
      </template>
      <EmptyState v-else :icon="ScrollText" title="暂无日志" description="连接内核后，日志会实时显示在这里。" />
    </div>
  </div>
</template>

<style scoped>
.toolbar {
  display: flex;
  gap: 10px;
  align-items: center;
  margin-bottom: 12px;
}
.search {
  max-width: 280px;
}
.level {
  width: 140px;
}
.follow {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-left: auto;
  font-size: 13px;
  color: var(--text-2);
}

.log-box {
  height: calc(100vh - 250px);
  min-height: 300px;
  overflow: auto;
  padding: 8px 0;
  font-family: var(--font-mono);
  font-size: 12.5px;
  line-height: 1.65;
}
.line {
  display: grid;
  grid-template-columns: 96px 52px minmax(80px, 180px) 1fr;
  gap: 10px;
  padding: 1px 16px;
}
.line:hover {
  background: color-mix(in srgb, var(--text) 4%, transparent);
}
.ts,
.tg {
  color: var(--text-3);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}
.lv {
  font-weight: 600;
  color: var(--text-3);
}
.msg {
  white-space: pre-wrap;
  overflow-wrap: anywhere;
}
.info .lv { color: var(--accent); }
.warn .lv,
.warn .msg { color: var(--warn); }
.error .lv,
.error .msg { color: var(--err); }
</style>
