<script setup lang="ts">
// Clash linkage: connection status, Clash Verge injection state, the
// stand-alone script (for Clash Mi or manual use) and advanced settings.
import { computed, ref, watch } from "vue";
import { NAlert, NButton, NCheckbox, NCollapse, NCollapseItem, NInput, NTag, useMessage } from "naive-ui";
import { Copy } from "@lucide/vue";
import { MODE_TEXT, useTakeoverStore } from "@/stores/takeover";
import { useServiceStore } from "@/stores/service";
import type { ClashState } from "@/api/types";
import { errorMessage } from "@/utils/format";

const takeover = useTakeoverStore();
const service = useServiceStore();
const message = useMessage();

const controller = ref("");
const secret = ref("");
const group = ref("VeNet");
const target = ref("VeNet-Auto");
const dialer = ref(false);
const saving = ref(false);
const testing = ref(false);
const tested = ref<ClashState | null>(null);
const script = ref("");

const st = computed(() => takeover.status);
const settings = computed(() => st.value?.clash_settings);
const mode = computed(() => st.value?.mode ?? "system");
const clashMode = computed(() => mode.value === "clash_verge" || mode.value === "clash_mi");
const clash = computed(() => tested.value ?? st.value?.clash ?? null);

watch(
  settings,
  (c) => {
    if (!c) return;
    controller.value = c.controller;
    group.value = c.group;
    target.value = c.target;
  },
  { immediate: true },
);

// The script comes from the core so the injected and the copied versions match.
watch(
  [() => service.client, () => st.value?.port, () => settings.value?.group, () => settings.value?.target, dialer],
  async () => {
    const c = service.client;
    if (!c) return;
    try {
      script.value = await c.clashScript(dialer.value);
    } catch (e) {
      script.value = `// ${errorMessage(e)}`;
    }
  },
  { immediate: true },
);

async function test() {
  const c = service.client;
  if (!c) return;
  testing.value = true;
  try {
    tested.value = await c.testClash();
  } catch (e) {
    message.error(errorMessage(e));
  } finally {
    testing.value = false;
  }
}

async function save() {
  saving.value = true;
  try {
    await takeover.setClash(controller.value, secret.value ? secret.value : null, group.value, target.value);
    secret.value = "";
    tested.value = null;
    message.success("Clash 联动设置已保存");
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    saving.value = false;
  }
}

async function copy() {
  try {
    await navigator.clipboard.writeText(script.value);
    message.success("联动脚本已复制");
  } catch (e) {
    message.error(`复制失败：${errorMessage(e)}`);
  }
}
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <div>
        <h2 class="card-title">Clash 联动</h2>
        <p class="hint">
          Clash Verge / Clash Mi 模式下使用：Clash 先按自己的规则分流，原本直连的流量交给 VeNet 并线。内核通过 Clash 的控制接口切换
          {{ settings?.group ?? "VeNet" }} 策略组：打开接管时指向 VeNet，关闭或服务停止时切回 DIRECT。
        </p>
      </div>
      <NButton size="small" secondary :disabled="!service.connected || !clashMode" :loading="testing" @click="test">
        测试连接
      </NButton>
    </div>

    <div v-if="!clashMode" class="muted small">当前为{{ MODE_TEXT[mode] }}，不使用外部 Clash 联动。可在上方切换到 Clash Verge 或 Clash Mi 模式。</div>
    <template v-else>
      <div class="status">
        <span class="muted">{{ MODE_TEXT[mode] }}：</span>
        <template v-if="clash?.connected">
          <NTag size="small" type="success" :bordered="false">已连接</NTag>
          <span>mihomo {{ clash.version ?? "" }}</span>
          <NTag size="small" :type="clash.group_exists ? 'success' : 'warning'" :bordered="false">
            {{ clash.group_exists ? `${settings?.group} 组：${clash.current ?? "—"}` : `未找到 ${settings?.group} 组` }}
          </NTag>
        </template>
        <template v-else>
          <NTag size="small" :bordered="false">未连接</NTag>
          <span class="muted">{{ clash?.error ?? "没有检测到正在运行的客户端" }}</span>
        </template>
      </div>

      <template v-if="mode === 'clash_verge'">
        <NAlert v-if="st?.verge?.error" type="error" :bordered="false" class="alert">{{ st.verge.error }}</NAlert>
        <NAlert v-else-if="st?.verge?.injected && !clash?.group_exists" type="info" :bordered="false" class="alert">
          联动代码已写入 {{ st.verge.script_path }}。请在 Clash Verge 中重新加载配置（或重启 Clash Verge）后点“测试连接”。
        </NAlert>
        <div v-else-if="st?.verge?.injected" class="muted small">联动代码已写入 {{ st.verge.script_path }}（原脚本已备份，关闭接管时自动还原）。</div>
        <div v-else-if="st?.verge?.installed" class="muted small">
          Clash Verge 的全局扩展脚本保持原样。打开“接管网络”时写入联动代码，关闭时还原。
        </div>
      </template>

      <template v-if="mode === 'clash_mi'">
        <NAlert v-if="!clash?.group_exists" type="info" :bordered="false" class="alert">
          复制下面的联动脚本，加到 Clash Mi 的覆写 / 扩展脚本中并重新加载；如果 VeNet 找不到 Clash Mi，请在“高级”中填写它的控制接口地址和密钥。
        </NAlert>
        <div class="script-head">
          <span class="label">联动脚本</span>
          <NCheckbox v-model:checked="dialer" size="small">代理节点的连接也经 VeNet 分配（mux / hysteria2 / tuic 节点无效）</NCheckbox>
          <NButton size="small" secondary @click="copy">
            <template #icon><Copy :size="14" /></template>
            复制
          </NButton>
        </div>
        <pre class="script selectable">{{ script }}</pre>
      </template>

      <NCollapse class="advanced">
        <NCollapseItem title="高级：控制接口与策略组名称" name="adv">
          <div class="grid">
            <span class="label">控制接口</span>
            <NInput v-model:value="controller" size="small" placeholder="留空：自动查找客户端的控制管道；或填 127.0.0.1:端口" />
            <span class="label">密钥</span>
            <NInput
              v-model:value="secret"
              size="small"
              type="password"
              show-password-on="click"
              :placeholder="settings?.has_secret ? '已保存（留空则不修改）' : '使用 127.0.0.1:端口 时填写 secret'"
            />
            <span class="label">策略组</span>
            <NInput v-model:value="group" size="small" />
            <span class="label">VeNet 成员</span>
            <NInput v-model:value="target" size="small" />
          </div>
          <div class="adv-actions">
            <span class="muted small">修改策略组名称后，Clash Verge 模式会自动更新联动代码；Clash Mi 需重新复制脚本。</span>
            <NButton size="small" type="primary" :disabled="!service.connected" :loading="saving" @click="save">保存</NButton>
          </div>
        </NCollapseItem>
      </NCollapse>
    </template>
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
  margin-bottom: 12px;
}
.hint {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.6;
}
.status {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  font-size: 13px;
  margin-bottom: 12px;
}
.alert {
  margin-bottom: 12px;
}
.script-head {
  display: flex;
  align-items: center;
  gap: 12px;
  margin-bottom: 8px;
}
.script-head .n-checkbox {
  margin-right: auto;
}
.label {
  font-size: 13px;
  color: var(--text-3);
}
.small {
  font-size: 12.5px;
}
.script {
  margin: 0;
  padding: 12px 14px;
  border-radius: 10px;
  background: var(--bg);
  border: 1px solid var(--border);
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.55;
  max-height: 260px;
  overflow: auto;
  white-space: pre;
}
.advanced {
  margin-top: 12px;
}
.grid {
  display: grid;
  grid-template-columns: 80px 1fr;
  gap: 8px 12px;
  align-items: center;
}
.adv-actions {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 12px;
}
</style>
