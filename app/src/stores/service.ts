// Service lifecycle (via Tauri/SCM) and the live connection to the core's control API.
import { defineStore } from "pinia";
import { computed, ref, shallowRef } from "vue";
import * as tauri from "@/api/tauri";
import { CoreClient } from "@/api/core";
import type { CommandResult, Health, ServiceStatus } from "@/api/types";
import { errorMessage } from "@/utils/format";
import { useLogsStore } from "./logs";
import { useStatsStore } from "./stats";

const POLL_MS = 2000;
/** No heartbeat for this long means the connection is dead. */
const STALE_MS = 5000;

export type ConnState = "disconnected" | "connecting" | "connected";
export type BusyAction = "install" | "uninstall" | "start" | "stop" | null;

export const useServiceStore = defineStore("service", () => {
  const status = ref<ServiceStatus | null>(null);
  const statusError = ref<string | null>(null);
  const conn = ref<ConnState>("disconnected");
  const connError = ref<string | null>(null);
  const health = ref<Health | null>(null);
  const busy = ref<BusyAction>(null);
  const client = shallowRef<CoreClient | null>(null);

  let ws: WebSocket | null = null;
  let lastBeat = 0;
  let lastPid: number | null = null;
  let timer: number | undefined;

  const state = computed(() => status.value?.state ?? "unknown");
  const installed = computed(() => !!status.value && status.value.state !== "not_installed");
  const connected = computed(() => conn.value === "connected");

  /** One-line summary for the sidebar badge. */
  const summary = computed<{ tone: "ok" | "warn" | "err" | "idle"; text: string }>(() => {
    if (conn.value === "connected") {
      return { tone: "ok", text: health.value?.mode === "console" ? "内核运行中（调试）" : "内核运行中" };
    }
    if (!tauri.canConnect) return { tone: "idle", text: "浏览器预览" };
    switch (state.value) {
      case "not_installed":
        return { tone: "idle", text: "服务未安装" };
      case "stopped":
        return { tone: "warn", text: "服务已停止" };
      case "start_pending":
        return { tone: "warn", text: "服务启动中" };
      case "stop_pending":
        return { tone: "warn", text: "服务停止中" };
      case "running":
        return { tone: conn.value === "connecting" ? "warn" : "err", text: conn.value === "connecting" ? "正在连接" : "无法连接内核" };
      default:
        return { tone: "idle", text: "状态未知" };
    }
  });

  function dropConnection(reason: string | null) {
    if (ws) {
      ws.onclose = null;
      ws.onerror = null;
      ws.close();
      ws = null;
    }
    client.value = null;
    conn.value = "disconnected";
    connError.value = reason;
  }

  async function connect() {
    if (conn.value !== "disconnected") return;
    conn.value = "connecting";
    try {
      const c = new CoreClient(await tauri.controlEndpoint());
      const h = await c.health();
      const logs = useLogsStore();
      const stats = useStatsStore();
      if (lastPid !== null && lastPid !== h.pid) {
        logs.reset();
        stats.reset();
      }
      lastPid = h.pid;

      lastBeat = Date.now();
      ws = c.events(
        (ev) => {
          lastBeat = Date.now();
          if (ev.type === "heartbeat" && health.value) health.value = { ...health.value, uptime_secs: ev.uptime_secs };
          else if (ev.type === "log") logs.push(ev);
          else if (ev.type === "stats") stats.push(ev);
        },
        () => dropConnection("与内核的连接已断开"),
      );
      health.value = h;
      client.value = c;
      conn.value = "connected";
      connError.value = null;
      logs.load(await c.logs(500));
    } catch (e) {
      dropConnection(errorMessage(e));
    }
  }

  async function refresh() {
    if (tauri.inTauri) {
      try {
        status.value = await tauri.serviceStatus();
        statusError.value = null;
      } catch (e) {
        statusError.value = errorMessage(e);
      }
    }
    if (conn.value === "connected" && Date.now() - lastBeat > STALE_MS) {
      dropConnection("内核无响应");
    }
    // Connect whenever a core may be listening: the service, or a console `venet-core run`.
    if (conn.value === "disconnected" && tauri.canConnect) {
      await connect();
    }
  }

  function start() {
    if (timer !== undefined) return;
    void refresh();
    timer = window.setInterval(() => void refresh(), POLL_MS);
  }

  async function run<T>(action: Exclude<BusyAction, null>, fn: () => Promise<T>): Promise<T> {
    busy.value = action;
    try {
      return await fn();
    } finally {
      busy.value = null;
      await refresh();
    }
  }

  const install = (autoStart: boolean): Promise<CommandResult> =>
    run("install", async () => {
      dropConnection(null);
      return tauri.serviceInstall(autoStart);
    });

  const uninstall = (purge: boolean): Promise<CommandResult> =>
    run("uninstall", async () => {
      dropConnection(null);
      return tauri.serviceUninstall(purge);
    });

  const startService = () => run("start", () => tauri.serviceStart());
  const stopService = () =>
    run("stop", async () => {
      await tauri.serviceStop();
      dropConnection(null);
    });

  return {
    status,
    statusError,
    conn,
    connError,
    health,
    busy,
    client,
    state,
    installed,
    connected,
    summary,
    start,
    refresh,
    install,
    uninstall,
    startService,
    stopService,
  };
});
