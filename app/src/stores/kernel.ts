// Built-in kernel (bundled mihomo): proxy mode and whether it runs.
// Shared by the sidebar switch and the proxies page.
import { defineStore } from "pinia";
import { computed, ref } from "vue";
import type { ProxyMode } from "@/api/types";
import { useServiceStore } from "./service";
import { useTakeoverStore } from "./takeover";

export const PROXY_MODE_TEXT: Record<ProxyMode, string> = {
  rule: "规则",
  global: "全局",
  direct: "直连",
};

export const useKernelStore = defineStore("kernel", () => {
  const service = useServiceStore();
  const takeover = useTakeoverStore();
  const mode = ref<ProxyMode>("rule");
  const running = ref(false);
  /** A subscription is selected (standby needs one). */
  const hasProfile = ref(false);
  const switching = ref(false);

  /** The built-in kernel is the selected takeover mode. */
  const active = computed(() => takeover.status?.mode === "builtin");

  async function refresh() {
    const c = service.client;
    if (!c) return;
    try {
      const k = await c.kernel();
      mode.value = k.mode;
      running.value = k.status.running;
      hasProfile.value = k.active !== null;
    } catch {
      /* keep last known */
    }
  }

  /** Saved, and applied live when mihomo runs (no restart). */
  async function setMode(m: ProxyMode) {
    const c = service.client;
    if (!c || m === mode.value) return;
    const before = mode.value;
    mode.value = m;
    switching.value = true;
    try {
      await c.setProxyMode(m);
    } catch (e) {
      mode.value = before;
      throw e;
    } finally {
      switching.value = false;
    }
  }

  return { mode, running, hasProfile, switching, active, refresh, setMode };
});
