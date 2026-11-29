<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { NAlert, NButton, NInputNumber, NRadioButton, NRadioGroup, NSwitch, NTag, useMessage } from "naive-ui";
import { EFFECTIVE_TEXT, MODE_OPTIONS, useTakeoverStore } from "@/stores/takeover";
import { useServiceStore } from "@/stores/service";
import { useTakeoverActions } from "@/composables/useTakeoverActions";
import type { TakeoverMode } from "@/api/types";
import { errorMessage } from "@/utils/format";

const DEFAULT_PORT = 10823;
const takeover = useTakeoverStore();
const service = useServiceStore();
const actions = useTakeoverActions();
const message = useMessage();
const port = ref<number | null>(DEFAULT_PORT);
const saving = ref(false);

const s = computed(() => takeover.status);
watch(
  () => s.value?.port,
  (p) => {
    if (p) port.value = p;
  },
  { immediate: true },
);

async function savePort() {
  saving.value = true;
  try {
    await takeover.setPort(port.value ?? DEFAULT_PORT);
    message.success(
      s.value?.mode === "clash_mi"
        ? "端口已保存，请重新复制联动脚本并在 Clash Mi 中更新"
        : s.value?.mode === "clash_verge"
          ? "端口已保存，联动代码已更新，请在 Clash Verge 中重新加载配置"
          : "端口已保存",
    );
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    saving.value = false;
  }
}

const effectiveTag = computed(() => {
  const e = s.value?.effective ?? "off";
  return { text: EFFECTIVE_TEXT[e], type: e === "blocked" ? "warning" : e === "off" ? "default" : "success" } as const;
});
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <div>
        <h2 class="card-title">接管网络</h2>
        <p class="hint">
          开启后按所选模式接管流量，并按连接分配到已注册的网卡（未注册时使用在线的 WLAN / 以太网卡）。关闭后恢复原网络配置。
        </p>
      </div>
      <div class="state">
        <NTag size="small" :type="effectiveTag.type" :bordered="false">{{ effectiveTag.text }}</NTag>
        <NSwitch :value="takeover.on && service.connected" :loading="takeover.switching" @update:value="actions.setEnabled" />
      </div>
    </div>

    <NAlert v-if="s?.problem" type="warning" :bordered="false" class="alert">
      <span class="code mono selectable">{{ s.problem.code }}</span>{{ s.problem.message }}
    </NAlert>

    <div class="row">
      <span class="label">接管模式</span>
      <NRadioGroup
        :value="s?.mode ?? 'system'"
        size="small"
        :disabled="!service.connected"
        @update:value="(m: TakeoverMode) => actions.setMode(m)"
      >
        <NRadioButton v-for="o in MODE_OPTIONS" :key="o.value" :value="o.value">{{ o.label }}</NRadioButton>
      </NRadioGroup>
    </div>
    <ul class="tips">
      <li><b>系统模式</b>（默认）：将 Windows 系统代理指向 VeNet，关闭时恢复原设置。开启前需关闭其他代理软件的系统代理和 TUN。</li>
      <li><b>Clash Verge</b>：Clash Verge 在上游按规则分流，直连流量交给 VeNet。联动代码自动写入其全局扩展脚本。</li>
      <li><b>Clash Mi</b>：联动方式同 Clash Verge，联动脚本需手动加入 Clash Mi 的覆写 / 扩展脚本。</li>
      <li><b>内置内核</b>：由打包的 mihomo 按订阅规则分流，直连流量交给 VeNet 并线。</li>
    </ul>

    <div class="row">
      <span class="label">监听端口</span>
      <NInputNumber v-model:value="port" size="small" :min="1024" :max="65535" :show-button="false" class="port" :disabled="!service.connected" />
      <NButton size="small" secondary :disabled="!service.connected || port === s?.port" :loading="saving" @click="savePort">保存</NButton>
      <span class="muted small">
        默认 {{ DEFAULT_PORT }}，仅监听本机，支持 SOCKS5 与 HTTP
        <template v-if="s?.entry.running"> · 运行中</template>
        <template v-else-if="s?.entry.error"> · {{ s.entry.error }}</template>
      </span>
    </div>
  </section>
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
.state {
  display: flex;
  align-items: center;
  gap: 10px;
  padding-top: 2px;
  white-space: nowrap;
}
.code {
  margin-right: 8px;
  padding: 1px 6px;
  border-radius: 4px;
  font-size: 12px;
  background: var(--border);
}
.alert {
  margin-bottom: 14px;
}
.row {
  display: flex;
  align-items: center;
  gap: 10px;
  margin-top: 6px;
}
.label {
  width: 72px;
  flex-shrink: 0;
  font-size: 13px;
  color: var(--text-3);
}
.port {
  width: 110px;
}
.small {
  font-size: 12px;
}
.tips {
  margin: 8px 0 14px 82px;
  padding-left: 16px;
  font-size: 12.5px;
  color: var(--text-2);
  line-height: 1.8;
}
</style>
