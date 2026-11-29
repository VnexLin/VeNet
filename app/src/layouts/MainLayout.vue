<script setup lang="ts">
import { onMounted } from "vue";
import { RouterLink, RouterView } from "vue-router";
import { ArrowLeftRight, FileStack, Globe, LayoutDashboard, Network, ScrollText, Settings } from "@lucide/vue";
import StatusDot from "@/components/StatusDot.vue";
import TakeoverSwitch from "@/components/TakeoverSwitch.vue";
import { useServiceStore } from "@/stores/service";
import { useTakeoverStore } from "@/stores/takeover";

const service = useServiceStore();
const takeover = useTakeoverStore();
onMounted(() => {
  service.start();
  takeover.start();
});

const nav = [
  { to: "/overview", label: "概览", icon: LayoutDashboard },
  { to: "/proxies", label: "代理", icon: Globe },
  { to: "/subscriptions", label: "订阅", icon: FileStack },
  { to: "/adapters", label: "网卡", icon: Network },
  { to: "/connections", label: "连接", icon: ArrowLeftRight },
  { to: "/logs", label: "日志", icon: ScrollText },
  { to: "/settings", label: "设置", icon: Settings },
];
</script>

<template>
  <div class="shell">
    <aside class="sidebar">
      <div class="brand">
        <svg class="logo" viewBox="0 0 1024 1024" aria-hidden="true">
          <rect x="64" y="64" width="896" height="896" rx="208" fill="var(--accent)" />
          <path d="M260 340 C 420 340, 460 512, 620 512" fill="none" stroke="#fff" stroke-width="72" stroke-linecap="round" />
          <path d="M260 684 C 420 684, 460 512, 620 512" fill="none" stroke="#fff" stroke-opacity=".7" stroke-width="72" stroke-linecap="round" />
          <path d="M620 512 L 770 512" fill="none" stroke="#fff" stroke-width="96" stroke-linecap="round" />
        </svg>
        <span class="name">VeNet</span>
      </div>

      <TakeoverSwitch />

      <nav class="nav">
        <RouterLink v-for="item in nav" :key="item.to" :to="item.to" class="nav-item" active-class="active">
          <component :is="item.icon" :size="18" :stroke-width="1.8" />
          <span>{{ item.label }}</span>
        </RouterLink>
      </nav>

      <RouterLink to="/settings" class="status" :title="service.connError ?? service.statusError ?? ''">
        <StatusDot :tone="service.summary.tone" :pulse="service.summary.tone === 'ok'" />
        <span>{{ service.summary.text }}</span>
      </RouterLink>
    </aside>

    <main class="content">
      <div class="content-inner">
        <RouterView v-slot="{ Component }">
          <Transition name="fade" mode="out-in">
            <component :is="Component" />
          </Transition>
        </RouterView>
      </div>
    </main>
  </div>
</template>

<style scoped>
.shell {
  display: flex;
  height: 100%;
}

.sidebar {
  width: 208px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  padding: 18px 12px 14px;
  background: var(--sidebar-bg);
  border-right: 1px solid var(--border);
}

.brand {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 4px 10px 22px;
}
.logo {
  width: 28px;
  height: 28px;
}
.name {
  font-size: 17px;
  font-weight: 650;
  letter-spacing: 0.2px;
}

.nav {
  display: flex;
  flex-direction: column;
  gap: 2px;
  flex: 1;
}

.nav-item {
  display: flex;
  align-items: center;
  gap: 12px;
  height: 38px;
  padding: 0 12px;
  border-radius: 8px;
  color: var(--text-2);
  text-decoration: none;
  transition: background-color 0.15s, color 0.15s;
}
.nav-item:hover {
  background: color-mix(in srgb, var(--text) 6%, transparent);
  color: var(--text);
}
.nav-item.active {
  background: var(--accent-soft);
  color: var(--accent);
  font-weight: 600;
}

.status {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 10px 12px;
  border-radius: 8px;
  font-size: 12.5px;
  color: var(--text-2);
  text-decoration: none;
  background: var(--surface);
  border: 1px solid var(--border);
}
.status:hover {
  color: var(--text);
}

.content {
  flex: 1;
  overflow: auto;
}
.content-inner {
  max-width: 1080px;
  margin: 0 auto;
  padding: 28px 32px 40px;
}

.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.12s ease;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
