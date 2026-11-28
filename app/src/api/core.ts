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
  ProxyStatus,
} from "./types";

export class CoreClient {
  constructor(readonly endpoint: ControlEndpoint) {}

  private async request<T>(method: "GET" | "POST" | "PUT", path: string, body?: unknown, timeoutMs = 4000): Promise<T> {
    const headers: Record<string, string> = { Authorization: `Bearer ${this.endpoint.token}` };
    if (body !== undefined) headers["Content-Type"] = "application/json";
    const res = await fetch(this.endpoint.base_url + path, {
      method,
      headers,
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: AbortSignal.timeout(timeoutMs),
    });
    if (res.status === 401) throw new Error("内核拒绝了访问令牌");
    if (!res.ok) {
      let msg = `内核返回 HTTP ${res.status}`;
      try {
        const err = (await res.json()) as { error?: string };
        if (err.error) msg = err.error;
      } catch {
        /* not JSON */
      }
      throw new Error(msg);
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

  proxy(): Promise<ProxyStatus> {
    return this.request("GET", "/api/v1/proxy");
  }

  setProxy(enabled: boolean, listen: string): Promise<ProxyStatus> {
    return this.request("PUT", "/api/v1/proxy", { enabled, listen }, 8000);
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
