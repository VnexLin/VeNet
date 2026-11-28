// Wrappers around the Tauri commands exposed by app/src-tauri/src/lib.rs.
import { invoke, isTauri } from "@tauri-apps/api/core";
import type { CommandResult, ControlEndpoint, ServiceStatus } from "./types";

export const inTauri = isTauri();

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
export const controlEndpoint = () => call<ControlEndpoint>("control_endpoint");
