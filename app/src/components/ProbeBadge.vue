<script setup lang="ts">
import { computed } from "vue";
import { NButton, NTooltip } from "naive-ui";
import { RefreshCw } from "@lucide/vue";
import type { ProbeState } from "@/stores/adapters";

const props = defineProps<{ state?: ProbeState }>();
defineEmits<{ probe: [] }>();

const view = computed(() => {
  const s = props.state;
  if (!s) return { tone: "idle", text: "未检测", tip: "通过这张网卡建立 TCP 连接，检查能否出网" };
  if (s.status === "pending") return { tone: "idle", text: "检测中…", tip: "" };
  if (s.status === "error") return { tone: "err", text: "检测失败", tip: s.error };
  const r = s.result;
  return r.ok
    ? { tone: "ok", text: `可出网 · ${r.latency_ms} ms`, tip: `${r.local} → ${r.target}` }
    : { tone: "err", text: "无法出网", tip: r.error ?? "" };
});
</script>

<template>
  <span class="probe">
    <NTooltip :disabled="!view.tip">
      <template #trigger>
        <span class="text" :class="view.tone">{{ view.text }}</span>
      </template>
      {{ view.tip }}
    </NTooltip>
    <NButton
      quaternary
      circle
      size="tiny"
      :disabled="state?.status === 'pending'"
      title="重新检测"
      @click="$emit('probe')"
    >
      <RefreshCw :size="13" :class="{ spin: state?.status === 'pending' }" />
    </NButton>
  </span>
</template>

<style scoped>
.probe {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  font-size: 12.5px;
}
.text { color: var(--text-3); }
.text.ok { color: var(--ok); }
.text.err { color: var(--err); }
.spin { animation: spin 1s linear infinite; }
@keyframes spin { to { transform: rotate(360deg); } }
</style>
