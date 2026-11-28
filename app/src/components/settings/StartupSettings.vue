<script setup lang="ts">
// Launch at login, silent start (tray only) and close-to-tray.
import { onMounted, ref } from "vue";
import { NAlert, NSwitch, useMessage } from "naive-ui";
import * as tauri from "@/api/tauri";
import { usePrefsStore } from "@/stores/prefs";
import { errorMessage } from "@/utils/format";

const prefs = usePrefsStore();
const message = useMessage();
const state = ref<tauri.AutostartState | null>(null);
const busy = ref(false);
const loadError = ref<string | null>(null);

async function load() {
  if (!tauri.inTauri) return;
  try {
    state.value = await tauri.autostartGet();
    loadError.value = null;
  } catch (e) {
    loadError.value = errorMessage(e);
  }
}

async function set(enabled: boolean, silent: boolean) {
  busy.value = true;
  try {
    state.value = await tauri.autostartSet(enabled, silent);
    message.success(enabled ? (silent ? "已设置：登录后在托盘中静默启动" : "已设置：登录后自动打开 VeNet") : "已取消开机自启");
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    busy.value = false;
  }
}

onMounted(load);
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <h2 class="card-title">启动</h2>
    </div>
    <NAlert v-if="!tauri.inTauri" type="info" :bordered="false" class="alert">在浏览器中预览时无法设置开机自启。</NAlert>
    <NAlert v-else-if="loadError" type="error" :bordered="false" class="alert">{{ loadError }}</NAlert>
    <div class="rows">
      <label class="row">
        <NSwitch
          :value="state?.enabled ?? false"
          :disabled="!tauri.inTauri || busy"
          :loading="busy"
          @update:value="(v: boolean) => set(v, state?.silent ?? true)"
        />
        <div>
          <div>登录 Windows 后自动打开 VeNet</div>
          <div class="muted small">
            只影响界面。接管网络由内核服务负责：安装服务时选择“开机自动启动”，接管会在开机后自动恢复。
          </div>
        </div>
      </label>
      <label class="row">
        <NSwitch
          :value="state?.silent ?? false"
          :disabled="!tauri.inTauri || busy || !state?.enabled"
          @update:value="(v: boolean) => set(true, v)"
        />
        <div>
          <div>静默启动</div>
          <div class="muted small">开机自启时不弹出窗口，只在任务栏托盘显示图标，点击图标打开。</div>
        </div>
      </label>
      <label class="row">
        <NSwitch v-model:value="prefs.closeToTray" :disabled="!tauri.inTauri" />
        <div>
          <div>关闭窗口时最小化到托盘</div>
          <div class="muted small">关闭后从托盘图标的菜单“退出 VeNet”。退出界面不会停止内核服务和接管。</div>
        </div>
      </label>
      <div v-if="state?.enabled && !state.matches_this_exe" class="muted small warn">
        当前登记的启动项指向另一个 VeNet：{{ state.command }}。重新打开开关即可改为当前程序。
      </div>
    </div>
  </section>
</template>

<style scoped>
.section {
  padding: 18px 20px;
  margin-bottom: 14px;
}
.section-head {
  margin-bottom: 12px;
}
.alert {
  margin-bottom: 12px;
}
.rows {
  display: flex;
  flex-direction: column;
  gap: 14px;
  font-size: 13px;
}
.row {
  display: flex;
  gap: 12px;
  align-items: flex-start;
}
.small {
  font-size: 12px;
  margin-top: 2px;
  line-height: 1.6;
}
.warn {
  color: var(--warn);
}
</style>
