// Adapter list, registrations and probe results. Polled while a page that
// needs it is mounted (`useAdaptersPolling`).
import { defineStore } from "pinia";
import { computed, onMounted, onUnmounted, reactive, ref, shallowRef, watch } from "vue";
import type { ActionResult, AdaptersView, ProbeResult, VnicStatus } from "@/api/types";
import { errorMessage } from "@/utils/format";
import { useServiceStore } from "./service";

const POLL_MS = 3000;

export type ProbeState = { status: "pending" } | { status: "done"; result: ProbeResult } | { status: "error"; error: string };

export const useAdaptersStore = defineStore("adapters", () => {
  const service = useServiceStore();
  const view = shallowRef<AdaptersView | null>(null);
  const vnic = shallowRef<VnicStatus | null>(null);
  const error = ref<string | null>(null);
  const loading = ref(false);
  const probes = reactive<Record<string, ProbeState>>({});
  let users = 0;
  let timer: number | undefined;

  const onlineRegistered = computed(() => view.value?.registered.filter((r) => r.current?.up) ?? []);

  async function refresh() {
    const c = service.client;
    if (!c) return;
    loading.value = true;
    try {
      const [v, n] = await Promise.all([c.adapters(), c.vnic().catch(() => null)]);
      view.value = v;
      vnic.value = n;
      error.value = null;
    } catch (e) {
      error.value = errorMessage(e);
    } finally {
      loading.value = false;
    }
  }

  async function probe(guid: string) {
    const c = service.client;
    if (!c || probes[guid]?.status === "pending") return;
    probes[guid] = { status: "pending" };
    try {
      probes[guid] = { status: "done", result: await c.probe(guid) };
    } catch (e) {
      probes[guid] = { status: "error", error: errorMessage(e) };
    }
  }

  /** Probes every connected adapter that is registered or registrable with an address. */
  function probeUseful() {
    for (const a of view.value?.adapters ?? []) {
      if (a.up && !a.block_reason && a.gateways_v4.length && !probes[a.guid]) void probe(a.guid);
    }
  }

  async function register(guid: string, manageMetric: boolean, targetMetric: number): Promise<ActionResult> {
    const c = service.client;
    if (!c) throw new Error("未连接内核");
    try {
      return await c.register(guid, manageMetric, targetMetric);
    } finally {
      await refresh();
    }
  }

  async function unregister(id: string): Promise<ActionResult> {
    const c = service.client;
    if (!c) throw new Error("未连接内核");
    try {
      return await c.unregister(id);
    } finally {
      await refresh();
    }
  }

  function acquire() {
    users += 1;
    if (timer === undefined) {
      void refresh().then(probeUseful);
      timer = window.setInterval(() => void refresh(), POLL_MS);
    }
  }

  function release() {
    users = Math.max(0, users - 1);
    if (users === 0 && timer !== undefined) {
      window.clearInterval(timer);
      timer = undefined;
    }
  }

  // Reconnected to a (possibly restarted) core: reload right away.
  watch(
    () => service.client,
    (c) => {
      if (!c) {
        view.value = null;
        return;
      }
      if (users > 0) void refresh().then(probeUseful);
    },
  );

  return { view, vnic, error, loading, probes, onlineRegistered, refresh, probe, probeUseful, register, unregister, acquire, release };
});

/** Keeps the adapter list fresh while the calling component is mounted. */
export function useAdaptersPolling() {
  const store = useAdaptersStore();
  onMounted(() => store.acquire());
  onUnmounted(() => store.release());
  return store;
}
