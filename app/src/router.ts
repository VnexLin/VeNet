import { createRouter, createWebHashHistory, type RouteRecordRaw } from "vue-router";

export const routes: RouteRecordRaw[] = [
  { path: "/", redirect: "/overview" },
  { path: "/overview", name: "overview", component: () => import("./views/OverviewView.vue"), meta: { title: "概览" } },
  { path: "/adapters", name: "adapters", component: () => import("./views/AdaptersView.vue"), meta: { title: "网卡" } },
  { path: "/subscriptions", name: "subscriptions", component: () => import("./views/SubscriptionsView.vue"), meta: { title: "订阅" } },
  { path: "/proxies", name: "proxies", component: () => import("./views/ProxiesView.vue"), meta: { title: "代理" } },
  { path: "/connections", name: "connections", component: () => import("./views/ConnectionsView.vue"), meta: { title: "连接" } },
  { path: "/logs", name: "logs", component: () => import("./views/LogsView.vue"), meta: { title: "日志" } },
  { path: "/settings", name: "settings", component: () => import("./views/SettingsView.vue"), meta: { title: "设置" } },
];

export const router = createRouter({
  history: createWebHashHistory(),
  routes,
});
