// "接管网络" switch. The core does the actual work from its config; this
// store only reads the status and sends changes.
import { defineStore } from "pinia";
import { computed, ref, shallowRef, watch } from "vue";
import * as tauri from "@/api/tauri";
import type { TakeoverMode, TakeoverStatus } from "@/api/types";
import { errorMessage } from "@/utils/format";
import { formatProblem } from "@/utils/errors";
import { useServiceStore } from "./service";

const POLL_MS = 3000;
const START_WAIT_MS = 20000;

export const EFFECTIVE_TEXT = {
  off: "未接管",
  clash: "经 Clash 联动接管",
  system_proxy: "经系统代理接管",
  kernel: "内置内核接管中",
  blocked: "未能接管",
} as const;

export const MODE_TEXT: Record<TakeoverMode, string> = {
  system: "系统模式",
  clash_verge: "Clash Verge",
  clash_mi: "Clash Mi",
  builtin: "内置内核",
};

export const MODE_OPTIONS = (Object.keys(MODE_TEXT) as TakeoverMode[]).map((value) => ({ value, label: MODE_TEXT[value] }));

export const useTakeoverStore = defineStore("takeover", () => {
  const service = useServiceStore();
  const status = shallowRef<TakeoverStatus | null>(null);
  const error = ref<string | null>(null);
  const switching = ref(false);
  let timer: number | undefined;
  let lastEffective: string | null = null;

  const on = computed(() => status.value?.enabled ?? false);

  /** One-line description for the switch. */
  const summary = computed(() => {
    const s = status.value;
    if (!service.connected) {
      if (!service.installed && tauri.inTauri) return "内核服务未安装";
      return "内核未运行";
    }
    if (!s) return "读取中…";
    if (s.effective === "blocked") return s.problem ? formatProblem(s.problem) : EFFECTIVE_TEXT.blocked;
    if (s.effective === "system_proxy") return `${EFFECTIVE_TEXT.system_proxy}（127.0.0.1:${s.port}）`;
    if (s.effective === "off" && s.kernel_standby) return "未接管 · 内置内核待机（可在代理页选节点、测速）";
    return EFFECTIVE_TEXT[s.effective];
  });

  function accept(s: TakeoverStatus) {
    status.value = s;
    error.value = null;
    // System proxy changed: ask WinINet in this session to re-read it.
    const sysproxyNow = s.sysproxy.active ? "on" : "off";
    if (lastEffective !== null && lastEffective !== sysproxyNow) void tauri.refreshSystemProxy().catch(() => {});
    lastEffective = sysproxyNow;
  }

  async function refresh() {
    const c = service.client;
    if (!c) {
      status.value = null;
      return;
    }
    try {
      accept(await c.takeover());
    } catch (e) {
      error.value = errorMessage(e);
    }
  }

  function start() {
    if (timer !== undefined) return;
    void refresh();
    timer = window.setInterval(() => void refresh(), POLL_MS);
  }

  watch(
    () => service.client,
    () => void refresh(),
  );

  async function waitForCore(): Promise<void> {
    const deadline = Date.now() + START_WAIT_MS;
    while (Date.now() < deadline) {
      await service.refresh();
      if (service.client) return;
      await new Promise((r) => setTimeout(r, 500));
    }
    throw new Error("内核服务启动超时，请到设置页查看服务状态");
  }

  /** Starts the core service when it is installed but not running. */
  async function ensureCore() {
    if (service.client) return;
    if (!tauri.inTauri) throw new Error("请在 VeNet 应用内操作");
    if (!service.installed) throw new Error("内核服务尚未安装，请先在设置页安装");
    switching.value = true;
    try {
      if (service.state === "stopped") await tauri.serviceStart();
      await waitForCore();
      await refresh();
    } finally {
      switching.value = false;
    }
  }

  async function setEnabled(enabled: boolean) {
    switching.value = true;
    try {
      if (enabled) await ensureCore();
      const c = service.client;
      if (!c) throw new Error("未连接内核");
      accept(await c.setTakeover(enabled));
    } finally {
      switching.value = false;
    }
  }

  async function setMode(mode: TakeoverMode) {
    const c = service.client;
    if (!c) throw new Error("未连接内核");
    accept(await c.setMode(mode));
  }

  async function setPort(port: number) {
    const c = service.client;
    if (!c) throw new Error("未连接内核");
    accept(await c.setPort(port));
  }

  async function setClash(controller: string, secret: string | null, group: string, target: string) {
    const c = service.client;
    if (!c) throw new Error("未连接内核");
    accept(await c.setClash(controller, secret, group, target));
  }

  return { status, error, switching, on, summary, start, refresh, ensureCore, setEnabled, setMode, setPort, setClash };
});
