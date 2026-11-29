// Wrappers around the Tauri commands exposed by app/src-tauri/src/lib.rs.
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { CommandResult, ControlEndpoint, ServiceStatus } from "./types";

export const inTauri = isTauri();

/**
 * Development only (`vite dev` in a plain browser): connect straight to a
 * console-mode core with `?devToken=<token from .dev-data/control.json>`.
 * Compiled out of production builds.
 */
function devEndpoint(): ControlEndpoint | null {
  if (!import.meta.env.DEV || inTauri) return null;
  try {
    const params = new URLSearchParams(location.search);
    const fromUrl = params.get("devToken");
    if (fromUrl) sessionStorage.setItem("venet.devToken", fromUrl);
    // `devPort` reaches a debug core on another control port (e.g. next to the installed service).
    const portParam = params.get("devPort");
    if (portParam && /^\d{2,5}$/.test(portParam)) sessionStorage.setItem("venet.devPort", portParam);
    const token = sessionStorage.getItem("venet.devToken");
    if (!token) return null;
    const port = sessionStorage.getItem("venet.devPort") ?? "47821";
    return { base_url: `http://127.0.0.1:${port}`, ws_url: `ws://127.0.0.1:${port}/api/v1/ws`, token };
  } catch {
    return null;
  }
}

/** True when the UI can reach a core: inside the app, or via the dev token. */
export const canConnect = inTauri || devEndpoint() !== null;

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!inTauri) {
    return Promise.reject(new Error("请在 VeNet 应用内打开此页面"));
  }
  return invoke<T>(cmd, args).catch((e: unknown) => {
    throw new Error(typeof e === "string" ? e : e instanceof Error ? e.message : String(e));
  });
}

export const serviceStatus = () => call<ServiceStatus>("service_status");
export const serviceStart = () => call<void>("service_start");
export const serviceStop = () => call<void>("service_stop");
/** Shows a UAC prompt; resolves after the elevated installer exits. */
export const serviceInstall = (autoStart: boolean) => call<CommandResult>("service_install", { autoStart });
/** Shows a UAC prompt; resolves after the elevated uninstaller exits. */
export const serviceUninstall = (purge: boolean) => call<CommandResult>("service_uninstall", { purge });
export const controlEndpoint = (): Promise<ControlEndpoint> => {
  const dev = devEndpoint();
  return dev ? Promise.resolve(dev) : call<ControlEndpoint>("control_endpoint");
};
export interface AutostartState {
  enabled: boolean;
  silent: boolean;
  command: string | null;
  matches_this_exe: boolean;
}

/** Launch at login (per-user Run key); `silent` starts with the tray icon only. */
export const autostartGet = () => call<AutostartState>("autostart_get");
export const autostartSet = (enabled: boolean, silent: boolean) => call<AutostartState>("autostart_set", { enabled, silent });
/** Closing the window hides VeNet to the tray instead of quitting. */
export const setCloseToTray = (enabled: boolean): Promise<void> =>
  inTauri ? call<void>("set_close_to_tray", { enabled }) : Promise.resolve();

/** Makes running programs re-read the Windows proxy settings (no-op outside the app). */
export const refreshSystemProxy = (): Promise<void> => (inTauri ? call<void>("refresh_system_proxy") : Promise.resolve());
