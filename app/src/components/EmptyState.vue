<script setup lang="ts">
import type { Component } from "vue";
defineProps<{ icon: Component; title: string; description?: string }>();
</script>

<template>
  <div class="empty">
    <div class="icon"><component :is="icon" :size="22" :stroke-width="1.7" /></div>
    <div class="title">{{ title }}</div>
    <div v-if="description" class="desc">{{ description }}</div>
    <div v-if="$slots.default" class="actions"><slot /></div>
  </div>
</template>

<style scoped>
.empty {
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  padding: 44px 24px;
}
.icon {
  display: grid;
  place-items: center;
  width: 48px;
  height: 48px;
  border-radius: 12px;
  background: var(--accent-soft);
  color: var(--accent);
  margin-bottom: 14px;
}
.title {
  font-weight: 600;
  font-size: 15px;
}
.desc {
  margin-top: 6px;
  color: var(--text-2);
  font-size: 13px;
  max-width: 420px;
  line-height: 1.6;
}
.actions {
  margin-top: 16px;
  display: flex;
  gap: 8px;
}
</style>
