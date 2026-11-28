<script setup lang="ts">
// Shown at the top of pages while the core is not reachable: explains why and
// offers the next step (install / start / open settings).
import { computed } from "vue";
import { useRouter } from "vue-router";
import { NButton } from "naive-ui";
import { PlugZap, Power, ServerOff } from "@lucide/vue";
import { useServiceStore } from "@/stores/service";
import { inTauri } from "@/api/tauri";
import { useServiceActions } from "@/composables/useServiceActions";

const service = useServiceStore();
const router = useRouter();
const actions = useServiceActions();

const view = computed(() => {
  if (!inTauri) return { icon: ServerOff, title: "浏览器预览模式", desc: "界面在浏览器中运行，无法管理服务。请通过 VeNet 应用打开。", action: null };
  switch (service.state) {
    case "not_installed":
      return { icon: PlugZap, title: "内核服务尚未安装", desc: "VeNet 通过一个 Windows 服务管理网卡与流量。安装时会弹出一次管理员授权。", action: "install" as const };
    case "stopped":
      return { icon: Power, title: "内核服务已停止", desc: "启动服务后才能管理网卡和查看连接。", action: "start" as const };
    case "running":
      return { icon: ServerOff, title: "无法连接到内核", desc: service.connError ?? "正在重试…", action: "settings" as const };
    default:
      return { icon: Power, title: "内核服务状态变化中", desc: "请稍候…", action: null };
  }
});
</script>

<template>
  <div v-if="!service.connected" class="callout card">
    <div class="icon"><component :is="view.icon" :size="20" :stroke-width="1.8" /></div>
    <div class="text">
      <div class="title">{{ view.title }}</div>
      <div class="desc">{{ view.desc }}</div>
    </div>
    <NButton v-if="view.action === 'install'" type="primary" :loading="service.busy === 'install'" @click="actions.install()">
      安装服务
    </NButton>
    <NButton v-else-if="view.action === 'start'" type="primary" :loading="service.busy === 'start'" @click="actions.start()">
      启动服务
    </NButton>
    <NButton v-else-if="view.action === 'settings'" secondary @click="router.push('/settings')">查看设置</NButton>
  </div>
</template>

<style scoped>
.callout {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 16px 18px;
  margin-bottom: 20px;
  border-color: color-mix(in srgb, var(--accent) 30%, var(--border));
  background: linear-gradient(0deg, var(--accent-soft), var(--accent-soft)), var(--surface);
}
.icon {
  display: grid;
  place-items: center;
  width: 38px;
  height: 38px;
  border-radius: 10px;
  background: var(--surface);
  color: var(--accent);
  flex-shrink: 0;
}
.text {
  flex: 1;
  min-width: 0;
}
.title {
  font-weight: 600;
}
.desc {
  margin-top: 3px;
  font-size: 13px;
  color: var(--text-2);
  overflow-wrap: anywhere;
}
</style>
