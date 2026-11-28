<script setup lang="ts">
// SOCKS5 entry settings (stored by the core in config.json).
import { ref, watch } from "vue";
import { NAlert, NButton, NInput, NSwitch, NTag, useMessage } from "naive-ui";
import { useServiceStore } from "@/stores/service";
import type { ProxyStatus } from "@/api/types";
import { errorMessage } from "@/utils/format";

const service = useServiceStore();
const message = useMessage();
const status = ref<ProxyStatus | null>(null);
const enabled = ref(false);
const listen = ref("127.0.0.1:10810");
const saving = ref(false);

async function load() {
  const c = service.client;
  if (!c) {
    status.value = null;
    return;
  }
  try {
    const s = await c.proxy();
    status.value = s;
    enabled.value = s.enabled;
    if (s.listen) listen.value = s.listen;
  } catch (e) {
    message.error(errorMessage(e));
  }
}

watch(() => service.client, () => void load(), { immediate: true });

async function save(nextEnabled = enabled.value) {
  const c = service.client;
  if (!c) return;
  saving.value = true;
  try {
    const s = await c.setProxy(nextEnabled, listen.value.trim());
    status.value = s;
    enabled.value = s.enabled;
    if (s.error) message.error(s.error, { duration: 8000, closable: true });
    else message.success(s.enabled ? `SOCKS5 入口已在 ${s.listen} 启动` : "SOCKS5 入口已关闭");
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
    await load();
  } finally {
    saving.value = false;
  }
}
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <div>
        <h2 class="card-title">SOCKS5 代理入口</h2>
        <p class="hint">
          浏览器或下载工具把代理设为这里的地址后，每个新连接会轮流分配到已注册的网卡。只监听本机，不需要认证。
        </p>
      </div>
      <div class="state">
        <NTag v-if="status?.running" size="small" type="success" :bordered="false">运行中</NTag>
        <NTag v-else size="small" :bordered="false">未运行</NTag>
        <NSwitch :value="enabled" :disabled="!service.connected" :loading="saving" @update:value="(v: boolean) => save(v)" />
      </div>
    </div>

    <NAlert v-if="status?.error" type="error" :bordered="false" class="alert">{{ status.error }}</NAlert>

    <div class="row">
      <span class="label">监听地址</span>
      <NInput v-model:value="listen" size="small" class="listen mono" :disabled="!service.connected" placeholder="127.0.0.1:10810" />
      <NButton size="small" secondary :disabled="!service.connected || listen.trim() === status?.listen" :loading="saving" @click="save()">
        保存
      </NButton>
    </div>

    <ul class="tips">
      <li>客户端请选择“由代理解析域名”（如 curl 的 <code>--socks5-hostname</code>、SwitchyOmega 的 SOCKS5）。VeNet 会经所选线路自己的 DNS 解析，避开代理 TUN 的虚假地址。</li>
      <li>单个连接的速度上限仍是一条线路；多线程下载或同时打开多个网站才会叠加带宽。</li>
      <li>局域网和本机地址不参与并线，直接走系统路由。</li>
    </ul>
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
}
.alert {
  margin-bottom: 14px;
}
.row {
  display: flex;
  align-items: center;
  gap: 10px;
}
.label {
  width: 88px;
  font-size: 13px;
  color: var(--text-3);
}
.listen {
  width: 220px;
}
.tips {
  margin: 14px 0 0;
  padding-left: 18px;
  font-size: 12.5px;
  color: var(--text-2);
  line-height: 1.8;
}
code {
  font-family: var(--font-mono);
  font-size: 12px;
}
</style>
