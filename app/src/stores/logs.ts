import { defineStore } from "pinia";
import { shallowRef, triggerRef } from "vue";
import type { LogEntry } from "@/api/types";

const MAX_ENTRIES = 2000;

export const useLogsStore = defineStore("logs", () => {
  // shallowRef + manual trigger: the list can be large and entries are immutable.
  const entries = shallowRef<LogEntry[]>([]);
  let lastSeq = 0;

  function trim() {
    if (entries.value.length > MAX_ENTRIES) {
      entries.value.splice(0, entries.value.length - MAX_ENTRIES);
    }
  }

  /** Replace with a snapshot from `/logs`, keeping newer entries that already arrived over WebSocket. */
  function load(snapshot: LogEntry[]) {
    const maxSnap = snapshot.length ? snapshot[snapshot.length - 1]!.seq : 0;
    const newer = entries.value.filter((e) => e.seq > maxSnap);
    entries.value = [...snapshot, ...newer];
    lastSeq = entries.value.length ? entries.value[entries.value.length - 1]!.seq : 0;
    trim();
    triggerRef(entries);
  }

  function push(entry: LogEntry) {
    if (entry.seq <= lastSeq) return;
    lastSeq = entry.seq;
    entries.value.push(entry);
    trim();
    triggerRef(entries);
  }

  /** The core restarted: sequence numbers start over. */
  function reset() {
    entries.value = [];
    lastSeq = 0;
    triggerRef(entries);
  }

  /** Clears the view only; the core keeps its own buffer. */
  function clearView() {
    entries.value = [];
    triggerRef(entries);
  }

  return { entries, load, push, reset, clearView };
});
