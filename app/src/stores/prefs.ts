// Per-user UI preferences, kept in localStorage (a convenience only).
import { defineStore } from "pinia";
import { ref, watch } from "vue";

export type ThemePref = "system" | "light" | "dark";
const KEY = "venet.theme";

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
  return { theme };
});
