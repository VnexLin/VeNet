<script setup lang="ts">
// Global "接管网络" switch with the takeover mode next to it (sidebar).
// Turning it on starts the core service when needed; the core then takes
// over according to the saved mode.
import { computed } from "vue";
import { NSelect, NSwitch } from "naive-ui";
import { MODE_OPTIONS, useTakeoverStore } from "@/stores/takeover";
import { useServiceStore } from "@/stores/service";
import { useTakeoverActions } from "@/composables/useTakeoverActions";
import type { TakeoverMode } from "@/api/types";

const takeover = useTakeoverStore();
const service = useServiceStore();
const actions = useTakeoverActions();

const tone = computed(() => {
  const s = takeover.status;
  if (!service.connected || !s || !s.enabled) return "idle";
  return s.effective === "blocked" ? "warn" : "ok";
});
</script>

<template>
  <div class="takeover" :class="tone">
    <div class="row">
      <span class="label">接管网络</span>
      <NSwitch :value="takeover.on && service.connected" :loading="takeover.switching" @update:value="actions.setEnabled" />
    </div>
    <NSelect
      class="mode"
      size="small"
      :value="takeover.status?.mode ?? 'system'"
      :options="MODE_OPTIONS"
      :disabled="!service.connected"
      @update:value="(m: TakeoverMode) => actions.setMode(m)"
    />
    <div class="summary" :title="takeover.summary">{{ takeover.summary }}</div>
  </div>
</template>

<style scoped>
.takeover {
  margin: 0 2px 18px;
  padding: 12px 12px 10px;
  border-radius: 10px;
  background: var(--surface);
  border: 1px solid var(--border);
}
.takeover.ok {
  border-color: color-mix(in srgb, var(--ok) 45%, var(--border));
}
.takeover.warn {
  border-color: color-mix(in srgb, var(--warn) 55%, var(--border));
}
.row {
  display: flex;
  align-items: center;
  justify-content: space-between;
}
.label {
  font-weight: 600;
  font-size: 13.5px;
}
.mode {
  margin-top: 10px;
}
.summary {
  margin-top: 8px;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-2);
  display: -webkit-box;
  -webkit-line-clamp: 3;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
.warn .summary {
  color: var(--warn);
}
</style>
