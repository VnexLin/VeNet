// Live traffic rates pushed by the core once per second, plus a short history
// for the rate chart.
import { defineStore } from "pinia";
import { shallowRef, triggerRef } from "vue";
import type { StatsSnapshot } from "@/api/types";

/** Seconds of history kept for the chart. */
export const HISTORY_SECS = 60;

export interface History {
  /** Unix seconds. */
  t: number[];
  /** Download bits/s per exit id, aligned with `t` (null = exit not present). */
  down: Map<string, (number | null)[]>;
  names: Map<string, string>;
}

export const useStatsStore = defineStore("stats", () => {
  const latest = shallowRef<StatsSnapshot | null>(null);
  const history = shallowRef<History>({ t: [], down: new Map(), names: new Map() });
  /** Exit id → color slot, assigned on first sight so colors follow the exit, not its rank. */
  const slots = new Map<string, number>();

  function slotOf(id: string): number {
    let s = slots.get(id);
    if (s === undefined) {
      s = slots.size;
      slots.set(id, s);
    }
    return s;
  }

  function push(s: StatsSnapshot) {
    latest.value = s;
    const h = history.value;
    h.t.push(Math.round(s.ts_ms / 1000));
    const seen = new Set<string>();
    for (const o of s.outbounds) {
      slotOf(o.id);
      seen.add(o.id);
      h.names.set(o.id, o.name);
      let series = h.down.get(o.id);
      if (!series) {
        series = new Array<number | null>(h.t.length - 1).fill(null);
        h.down.set(o.id, series);
      }
      series.push(o.down_bps);
    }
    for (const [id, series] of h.down) {
      if (!seen.has(id)) series.push(null);
    }
    if (h.t.length > HISTORY_SECS) {
      const drop = h.t.length - HISTORY_SECS;
      h.t.splice(0, drop);
      for (const [id, series] of h.down) {
        series.splice(0, drop);
        if (series.every((v) => v === null)) {
          h.down.delete(id);
          h.names.delete(id);
        }
      }
    }
    triggerRef(history);
  }

  function reset() {
    latest.value = null;
    history.value = { t: [], down: new Map(), names: new Map() };
  }

  return { latest, history, push, reset, slotOf };
});
