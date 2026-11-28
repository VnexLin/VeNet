<script setup lang="ts">
import { computed } from "vue";
import { NAlert, NButton, NRadioButton, NRadioGroup, NTag } from "naive-ui";
import PageHeader from "@/components/PageHeader.vue";
import StatusDot from "@/components/StatusDot.vue";
import TakeoverSettings from "@/components/settings/TakeoverSettings.vue";
import ClashSettings from "@/components/settings/ClashSettings.vue";
import KernelSettings from "@/components/settings/KernelSettings.vue";
import StartupSettings from "@/components/settings/StartupSettings.vue";
import { useServiceStore } from "@/stores/service";
import { usePrefsStore } from "@/stores/prefs";
import { useServiceActions } from "@/composables/useServiceActions";
import { inTauri } from "@/api/tauri";

const service = useServiceStore();
const prefs = usePrefsStore();
const actions = useServiceActions();

const STATE_TEXT: Record<string, string> = {
  not_installed: "未安装",
  stopped: "已停止",
  start_pending: "启动中",
  stop_pending: "停止中",
  running: "运行中",
  continue_pending: "恢复中",
  pause_pending: "暂停中",
  paused: "已暂停",
  unknown: "未知",
};
const START_TEXT: Record<string, string> = { auto: "开机自启", manual: "手动启动", disabled: "已禁用", other: "其他" };

const tone = computed(() => {
  switch (service.state) {
    case "running":
      return "ok" as const;
    case "not_installed":
    case "unknown":
      return "idle" as const;
    default:
      return "warn" as const;
  }
});

const s = computed(() => service.status);
const busy = computed(() => service.busy !== null);
const canStart = computed(() => service.state === "stopped");
const canStop = computed(() => service.state === "running");
const debugCore = computed(() => service.connected && service.health?.mode === "console");
</script>

<template>
  <div>
    <PageHeader title="设置" />
    <TakeoverSettings />
    <KernelSettings />

    <section class="card section">
      <div class="section-head">
        <div>
          <h2 class="card-title">内核服务</h2>
          <p class="hint">VeNetCore 以 SYSTEM 身份运行，负责所有需要管理员权限的操作。安装和卸载各需要一次 UAC 授权。</p>
        </div>
        <div class="state">
          <StatusDot :tone="tone" :pulse="tone === 'ok'" />
          {{ STATE_TEXT[service.state] }}
        </div>
      </div>

      <NAlert v-if="!inTauri" type="info" :bordered="false" class="alert">在浏览器中预览时无法管理服务。</NAlert>
      <NAlert v-if="debugCore" type="warning" :bordered="false" class="alert" title="当前连接的是调试内核">
        界面正连接 dev.cmd 启动的控制台内核（数据在 {{ service.health?.data_dir }}），它占用了控制端口，安装的服务无法同时运行。
        要调试服务：关闭 dev.cmd 后改用 <span class="mono">.\dev.cmd -Mode service</span>，再在这里安装。
      </NAlert>
      <NAlert v-else-if="service.statusError" type="error" :bordered="false" class="alert">{{ service.statusError }}</NAlert>
      <NAlert v-else-if="s && !s.core_exe_exists" type="error" :bordered="false" class="alert">
        找不到内核程序 {{ s.core_exe }}，请先构建 venet-core。
      </NAlert>
      <NAlert v-else-if="s?.path_mismatch" type="warning" :bordered="false" class="alert">
        已注册的服务指向另一个 venet-core.exe。点击“重新安装”可改为当前版本。
      </NAlert>

      <dl class="kv">
        <dt>启动方式</dt>
        <dd>{{ s?.start_type ? START_TEXT[s.start_type] : "—" }}</dd>
        <dt>进程 ID</dt>
        <dd>{{ s?.pid ?? "—" }}</dd>
        <dt>服务程序</dt>
        <dd class="mono selectable path">{{ s?.binary_path ?? "—" }}</dd>
        <dt>控制接口</dt>
        <dd>
          <NTag v-if="service.connected" size="small" type="success" :bordered="false">已连接</NTag>
          <NTag v-else size="small" :bordered="false">未连接</NTag>
          <span v-if="!service.connected && service.connError" class="muted conn-err">{{ service.connError }}</span>
        </dd>
      </dl>

      <div class="buttons">
        <template v-if="!service.installed">
          <NButton type="primary" :disabled="!inTauri || busy" :loading="service.busy === 'install'" @click="actions.install()">
            安装服务
          </NButton>
        </template>
        <template v-else>
          <NButton v-if="canStart" type="primary" :disabled="busy" :loading="service.busy === 'start'" @click="actions.start()">
            启动
          </NButton>
          <NButton v-if="canStop" :disabled="busy" :loading="service.busy === 'stop'" @click="actions.stop()">停止</NButton>
          <NButton secondary :disabled="busy" :loading="service.busy === 'install'" @click="actions.install()">重新安装</NButton>
          <NButton type="error" ghost :disabled="busy" :loading="service.busy === 'uninstall'" @click="actions.uninstall()">
            删除服务
          </NButton>
        </template>
      </div>
    </section>

    <ClashSettings />
    <StartupSettings />

    <section class="card section">
      <div class="section-head">
        <h2 class="card-title">外观</h2>
      </div>
      <NRadioGroup v-model:value="prefs.theme" size="small">
        <NRadioButton value="system">跟随系统</NRadioButton>
        <NRadioButton value="light">浅色</NRadioButton>
        <NRadioButton value="dark">深色</NRadioButton>
      </NRadioGroup>
    </section>

    <section class="card section">
      <div class="section-head">
        <h2 class="card-title">关于</h2>
      </div>
      <p class="hint about">
        VeNet {{ service.health?.version ?? "0.1.0" }} · 按连接把流量分配到多张网卡，叠加带宽。个人学习项目，请遵守所在网络的使用规定。
      </p>
    </section>
  </div>
</template>

<style scoped>
.section {
  padding: 18px 20px;
  margin-bottom: 14px;
}
.section-head {
  display: flex;
  justify-content: space-between;
  align-items: flex-start;
  gap: 16px;
  margin-bottom: 14px;
}
.hint {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.6;
}
.about {
  margin: 0;
}
.state {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 13px;
  white-space: nowrap;
  padding-top: 2px;
}
.alert {
  margin-bottom: 14px;
}
.kv {
  display: grid;
  grid-template-columns: 88px 1fr;
  gap: 10px 16px;
  margin: 0 0 18px;
  font-size: 13px;
}
dt {
  color: var(--text-3);
}
dd {
  margin: 0;
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
}
.path {
  font-size: 12px;
  overflow-wrap: anywhere;
}
.conn-err {
  font-size: 12px;
}
.buttons {
  display: flex;
  gap: 8px;
}
</style>
