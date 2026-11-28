<script setup lang="ts">
import { computed, watchEffect } from "vue";
import {
  NConfigProvider,
  NDialogProvider,
  NMessageProvider,
  darkTheme,
  dateZhCN,
  useOsTheme,
  zhCN,
  type GlobalThemeOverrides,
} from "naive-ui";
import MainLayout from "./layouts/MainLayout.vue";
import { usePrefsStore } from "./stores/prefs";

const prefs = usePrefsStore();
const osTheme = useOsTheme();
const isDark = computed(() => (prefs.theme === "system" ? osTheme.value === "dark" : prefs.theme === "dark"));

watchEffect(() => document.documentElement.classList.toggle("dark", isDark.value));

const fontFamily = '"Segoe UI Variable Text", "Segoe UI", "Microsoft YaHei UI", system-ui, sans-serif';
const fontFamilyMono = '"Cascadia Mono", Consolas, monospace';

const overrides = computed<GlobalThemeOverrides>(() => {
  const primary = isDark.value
    ? { primaryColor: "#6F8BFF", primaryColorHover: "#8AA0FF", primaryColorPressed: "#5874F0", primaryColorSuppl: "#6F8BFF" }
    : { primaryColor: "#4C6EF5", primaryColorHover: "#5C7CFA", primaryColorPressed: "#3B5BDB", primaryColorSuppl: "#5C7CFA" };
  return {
    common: { ...primary, borderRadius: "8px", borderRadiusSmall: "6px", fontFamily, fontFamilyMono, fontSize: "14px" },
    Card: { borderRadius: "12px" },
    Button: { fontWeight: "500" },
  };
});
</script>

<template>
  <NConfigProvider
    abstract
    :theme="isDark ? darkTheme : null"
    :theme-overrides="overrides"
    :locale="zhCN"
    :date-locale="dateZhCN"
  >
    <NMessageProvider placement="bottom-right">
      <NDialogProvider>
        <MainLayout />
      </NDialogProvider>
    </NMessageProvider>
  </NConfigProvider>
</template>
