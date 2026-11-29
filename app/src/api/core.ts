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
  KernelExtension,
  KernelSettings,
  KernelView,
  ProfileOutline,
  RuleEdits,
  PanelConns,
  PanelRule,
  ProxiesView,
  ProxyMode,
} from "./types";
import { CodedError, GUI_CODES } from "@/utils/errors";

export class CoreClient {
  constructor(readonly endpoint: ControlEndpoint) {}

  private async request<T>(method: "GET" | "POST" | "PUT", path: string, body?: unknown, timeoutMs = 4000): Promise<T> {
    const res = await this.send(method, path, body, timeoutMs);
    return (await res.json()) as T;
  }

  /** For endpoints that answer 204 No Content. */
  private async requestEmpty(method: "POST" | "PUT", path: string, body?: unknown, timeoutMs = 8000): Promise<void> {
    const res = await this.send(method, path, body, timeoutMs);
    // Drain the (empty) body so the request completes cleanly.
    await res.arrayBuffer().catch(() => undefined);
  }

  private async send(method: "GET" | "POST" | "PUT", path: string, body: unknown, timeoutMs: number): Promise<Response> {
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
    return res;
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

  kernel(): Promise<KernelView> {
    return this.request("GET", "/api/v1/kernel", undefined, 8000);
  }

  /** Applying settings may restart mihomo. */
  setKernelSettings(s: KernelSettings): Promise<KernelView> {
    return this.request("PUT", "/api/v1/kernel/settings", s, 30000);
  }

  /** Downloads the subscription (up to 30 s on the core side). */
  addProfile(name: string, url: string | null, content: string | null): Promise<KernelView> {
    return this.request("POST", "/api/v1/kernel/profiles", { name, url, content }, 45000);
  }

  profileAction(id: string, action: "update" | "activate" | "delete"): Promise<KernelView> {
    return this.request("POST", `/api/v1/kernel/profiles/${encodeURIComponent(id)}/${action}`, {}, 45000);
  }

  profileOutline(id: string): Promise<ProfileOutline> {
    return this.request("GET", `/api/v1/kernel/profiles/${encodeURIComponent(id)}/outline`, undefined, 8000);
  }

  /** Saving re-applies the config (may restart mihomo). */
  setProfileRules(id: string, edits: RuleEdits): Promise<ProfileOutline> {
    return this.request("PUT", `/api/v1/kernel/profiles/${encodeURIComponent(id)}/rules`, edits, 30000);
  }

  async profileContent(id: string): Promise<string> {
    const r = await this.request<{ content: string }>("GET", `/api/v1/kernel/profiles/${encodeURIComponent(id)}/content`, undefined, 8000);
    return r.content;
  }

  setProfileContent(id: string, content: string): Promise<void> {
    return this.requestEmpty("PUT", `/api/v1/kernel/profiles/${encodeURIComponent(id)}/content`, { content }, 30000);
  }

  extension(): Promise<KernelExtension> {
    return this.request("GET", "/api/v1/kernel/extend");
  }

  /** Dry-run on the active subscription first; saved only when it works. */
  setExtension(ext: KernelExtension): Promise<void> {
    return this.requestEmpty("PUT", "/api/v1/kernel/extend", ext, 30000);
  }

  async kernelPreview(): Promise<string> {
    const r = await this.request<{ content: string }>("GET", "/api/v1/kernel/preview", undefined, 15000);
    return r.content;
  }

  panelProxies(): Promise<ProxiesView> {
    return this.request("GET", "/api/v1/kernel/proxies", undefined, 8000);
  }

  panelSelect(group: string, name: string): Promise<void> {
    return this.requestEmpty("POST", "/api/v1/kernel/proxies/select", { group, name });
  }

  /** Latency of one node or of every member of a group: {name: ms}, 0 = failed. */
  panelDelay(target: { name: string } | { group: string }): Promise<Record<string, number>> {
    return this.request("POST", "/api/v1/kernel/delay", target, 15000);
  }

  setProxyMode(mode: ProxyMode): Promise<void> {
    return this.requestEmpty("PUT", "/api/v1/kernel/mode", { mode });
  }

  panelRules(): Promise<PanelRule[]> {
    return this.request("GET", "/api/v1/kernel/rules", undefined, 8000);
  }

  panelConnections(): Promise<PanelConns> {
    return this.request("GET", "/api/v1/kernel/connections");
  }

  /** Closes one connection, or all when `id` is omitted. */
  panelClose(id?: string): Promise<void> {
    return this.requestEmpty("POST", "/api/v1/kernel/connections/close", id ? { id } : {});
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
