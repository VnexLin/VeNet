<script setup lang="ts">
import { Network } from "@lucide/vue";
import PageHeader from "@/components/PageHeader.vue";
import EmptyState from "@/components/EmptyState.vue";
import ServiceCallout from "@/components/ServiceCallout.vue";
</script>

<template>
  <div>
    <PageHeader
      title="网卡"
      description="选择参与并线的物理网卡。注册与取消注册都由你手动确认；取消注册时会恢复原来的跃点数。"
    />
    <ServiceCallout />
    <div class="card">
      <EmptyState
        :icon="Network"
        title="网卡发现尚未接入"
        description="下一阶段会在这里列出内核发现的网卡，标注推荐或排除的原因，并支持注册、取消注册和跃点数管理。"
      />
    </div>
  </div>
</template>
