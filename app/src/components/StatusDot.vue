<script setup lang="ts">
defineProps<{ tone: "ok" | "warn" | "err" | "idle"; pulse?: boolean }>();
</script>

<template>
  <span class="dot" :class="[tone, { pulse }]" />
</template>

<style scoped>
.dot {
  position: relative;
  display: inline-block;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  flex-shrink: 0;
}
.ok { background: var(--ok); }
.warn { background: var(--warn); }
.err { background: var(--err); }
.idle { background: var(--idle); }

.pulse::after {
  content: "";
  position: absolute;
  inset: 0;
  border-radius: 50%;
  background: inherit;
  animation: pulse 2s ease-out infinite;
}
@keyframes pulse {
  0% { transform: scale(1); opacity: 0.6; }
  100% { transform: scale(2.6); opacity: 0; }
}
</style>
