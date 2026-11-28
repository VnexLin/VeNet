// Per-user UI preferences, kept in localStorage (a convenience only).
import { defineStore } from "pinia";
import { ref, watch } from "vue";
import { setCloseToTray } from "@/api/tauri";

export type ThemePref = "system" | "light" | "dark";
const KEY = "venet.theme";
const TRAY_KEY = "venet.closeToTray";

function readTray(): boolean {
  try {
    return localStorage.getItem(TRAY_KEY) !== "0";
  } catch {
    return true;
  }
}

function read(): ThemePref {
  try {
    const v = localStorage.getItem(KEY);
    if (v === "light" || v === "dark" || v === "system") return v;
  } catch {
    /* storage unavailable */
  }
  return "system";
}

export const usePrefsStore = defineStore("prefs", () => {
  const theme = ref<ThemePref>(read());
  watch(theme, (v) => {
    try {
      localStorage.setItem(KEY, v);
    } catch {
      /* storage unavailable */
    }
  });
  /** Closing the window hides VeNet to the tray (default on). */
  const closeToTray = ref(readTray());
  // Tell the Rust side now and on every change (it decides on close).
  watch(
    closeToTray,
    (v) => {
      try {
        localStorage.setItem(TRAY_KEY, v ? "1" : "0");
      } catch {
        /* storage unavailable */
      }
      void setCloseToTray(v).catch(() => {});
    },
    { immediate: true },
  );
  return { theme, closeToTray };
});
