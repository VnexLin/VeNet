// HTTP / WebSocket client for the core's control API (venet-core/src/api.rs).
import type { ControlEndpoint, CoreEvent, Health, LogEntry } from "./types";

export class CoreClient {
  constructor(readonly endpoint: ControlEndpoint) {}

  private async get<T>(path: string): Promise<T> {
    const res = await fetch(this.endpoint.base_url + path, {
      headers: { Authorization: `Bearer ${this.endpoint.token}` },
      signal: AbortSignal.timeout(4000),
    });
    if (res.status === 401) throw new Error("内核拒绝了访问令牌");
    if (!res.ok) throw new Error(`内核返回 HTTP ${res.status}`);
    return (await res.json()) as T;
  }

  health(): Promise<Health> {
    return this.get<Health>("/api/v1/health");
  }

  logs(limit = 500): Promise<LogEntry[]> {
    return this.get<LogEntry[]>(`/api/v1/logs?limit=${limit}`);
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
