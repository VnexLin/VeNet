// HTTP / WebSocket client for the core's control API (venet-core/src/api.rs).
import type {
  ActionResult,
  AdaptersView,
  ConnView,
  ControlEndpoint,
  CoreEvent,
  Health,
  LogEntry,
  ProbeResult,
  ClashState,
  Preflight,
  TakeoverMode,
  TakeoverStatus,
  VnicStatus,
} from "./types";
import { CodedError, GUI_CODES } from "@/utils/errors";

export class CoreClient {
  constructor(readonly endpoint: ControlEndpoint) {}

  private async request<T>(method: "GET" | "POST" | "PUT", path: string, body?: unknown, timeoutMs = 4000): Promise<T> {
    const headers: Record<string, string> = { Authorization: `Bearer ${this.endpoint.token}` };
    if (body !== undefined) headers["Content-Type"] = "application/json";
    let res: Response;
    try {
      res = await fetch(this.endpoint.base_url + path, {
        method,
        headers,
        body: body === undefined ? undefined : JSON.stringify(body),
        signal: AbortSignal.timeout(timeoutMs),
      });
    } catch (e) {
      const timeout = e instanceof DOMException && e.name === "TimeoutError";
      throw new CodedError(GUI_CODES.unreachable, timeout ? "内核响应超时" : "无法连接内核控制接口");
    }
    if (res.status === 401) throw new CodedError(GUI_CODES.token, "内核拒绝了访问令牌");
    if (!res.ok) {
      let code: string = GUI_CODES.http;
      let msg = `内核返回 HTTP ${res.status}`;
      try {
        const err = (await res.json()) as { code?: string; error?: string };
        if (err.error) msg = err.error;
        if (err.code) code = err.code;
      } catch {
        /* not JSON */
      }
      throw new CodedError(code, msg);
    }
    return (await res.json()) as T;
  }

  health(): Promise<Health> {
    return this.request("GET", "/api/v1/health");
  }

  logs(limit = 500): Promise<LogEntry[]> {
    return this.request("GET", `/api/v1/logs?limit=${limit}`);
  }

  adapters(): Promise<AdaptersView> {
    return this.request("GET", "/api/v1/adapters", undefined, 8000);
  }

  register(guid: string, manageMetric: boolean, targetMetric: number): Promise<ActionResult> {
    return this.request("POST", "/api/v1/adapters/register", {
      guid,
      manage_metric: manageMetric,
      target_metric: targetMetric,
    }, 10000);
  }

  unregister(id: string): Promise<ActionResult> {
    return this.request("POST", `/api/v1/adapters/${encodeURIComponent(id)}/unregister`, {}, 10000);
  }

  probe(guid: string): Promise<ProbeResult> {
    return this.request("POST", "/api/v1/adapters/probe", { guid }, 10000);
  }

  connections(): Promise<ConnView[]> {
    return this.request("GET", "/api/v1/connections");
  }

  vnic(): Promise<VnicStatus> {
    return this.request("GET", "/api/v1/vnic");
  }

  /** Creating the first Wintun adapter installs the driver, which can take a while. */
  installVnic(): Promise<ActionResult> {
    return this.request("POST", "/api/v1/vnic/install", {}, 60000);
  }

  uninstallVnic(): Promise<ActionResult> {
    return this.request("POST", "/api/v1/vnic/uninstall", {}, 60000);
  }

  setAdapterEnabled(id: string, enabled: boolean): Promise<ActionResult> {
    return this.request("POST", `/api/v1/adapters/${encodeURIComponent(id)}/enable`, { enabled }, 10000);
  }

  takeover(): Promise<TakeoverStatus> {
    return this.request("GET", "/api/v1/takeover");
  }

  setTakeover(enabled: boolean): Promise<TakeoverStatus> {
    return this.request("PUT", "/api/v1/takeover", { enabled }, 15000);
  }

  setMode(mode: TakeoverMode): Promise<TakeoverStatus> {
    return this.request("PUT", "/api/v1/settings/mode", { mode }, 15000);
  }

  setPort(port: number): Promise<TakeoverStatus> {
    return this.request("PUT", "/api/v1/settings/port", { port }, 15000);
  }

  /** `secret: null` keeps the stored secret. */
  setClash(controller: string, secret: string | null, group: string, target: string): Promise<TakeoverStatus> {
    return this.request("PUT", "/api/v1/settings/clash", { controller, secret, group, target }, 15000);
  }

  preflight(): Promise<Preflight> {
    return this.request("GET", "/api/v1/takeover/preflight", undefined, 8000);
  }

  async clashScript(dialer: boolean): Promise<string> {
    const res = await fetch(`${this.endpoint.base_url}/api/v1/clash/script?dialer=${dialer}`, {
      headers: { Authorization: `Bearer ${this.endpoint.token}` },
      signal: AbortSignal.timeout(4000),
    });
    if (!res.ok) throw new Error(`内核返回 HTTP ${res.status}`);
    return res.text();
  }

  testClash(): Promise<ClashState> {
    return this.request("POST", "/api/v1/clash/test", {}, 10000);
  }

  /** Opens the event stream. `onClose` fires once, whatever the reason. */
  events(onEvent: (e: CoreEvent) => void, onClose: () => void): WebSocket {
    const ws = new WebSocket(`${this.endpoint.ws_url}?token=${encodeURIComponent(this.endpoint.token)}`);
    let closed = false;
    const close = () => {
      if (!closed) {
        closed = true;
        onClose();
      }
    };
    ws.onmessage = (msg) => {
      try {
        onEvent(JSON.parse(msg.data as string) as CoreEvent);
      } catch {
        /* ignore malformed frames */
      }
    };
    ws.onclose = close;
    ws.onerror = close;
    return ws;
  }
}
