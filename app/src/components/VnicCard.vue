<script setup lang="ts">
// VeNet's own virtual adapter (Wintun): install / delete with confirmation.
import { computed, h, ref } from "vue";
import { NAlert, NButton, NTag, useDialog, useMessage } from "naive-ui";
import { Cable } from "@lucide/vue";
import { useAdaptersStore } from "@/stores/adapters";
import { useServiceStore } from "@/stores/service";
import type { ActionResult } from "@/api/types";
import { errorMessage } from "@/utils/format";

const store = useAdaptersStore();
const service = useServiceStore();
const dialog = useDialog();
const message = useMessage();
const busy = ref(false);

const v = computed(() => store.vnic);
const state = computed(() => {
  const s = v.value;
  if (!s) return { type: "default" as const, text: "—" };
  if (s.present) return { type: "success" as const, text: "已安装" };
  if (s.installed) return { type: "warning" as const, text: "已安装，未创建" };
  return { type: "default" as const, text: "未安装" };
});

async function run(fn: () => Promise<ActionResult>) {
  busy.value = true;
  try {
    const r = await fn();
    const detail = r.details.length ? `：${r.details.join("；")}` : "";
    message.success(`${r.message}${detail}`, { duration: 6000 });
  } catch (e) {
    message.error(errorMessage(e), { duration: 8000, closable: true });
  } finally {
    busy.value = false;
    await store.refresh();
  }
}

function install() {
  dialog.create({
    title: "安装 VeNet 虚拟网卡",
    style: "width: 480px",
    content: () =>
      h("div", { class: "dlg-note" }, [
        h("p", { style: "margin:0 0 8px" }, "将用 Wintun（WireGuard LLC）创建一张名为 VeNet 的虚拟网卡，供之后的 TUN 接管使用。"),
        h("ul", { class: "dlg-list" }, [
          h("li", "第一次创建时会安装 Wintun 驱动；如果 Clash 等软件已经装过，会直接复用；"),
          h("li", "目前只创建网卡，不设置地址和路由，不改变现有的网络流量；"),
          h("li", "网卡随内核服务一起出现和消失，服务每次启动时会自动重新创建；"),
          h("li", "可以随时在这里删除；删除内核服务时也会一并删除。"),
        ]),
      ]),
    positiveText: "安装",
    negativeText: "取消",
    onPositiveClick: () => {
      const c = service.client;
      if (c) void run(() => c.installVnic());
    },
  });
}

function uninstall() {
  dialog.warning({
    title: "删除 VeNet 虚拟网卡",
    content: "将移除 VeNet 虚拟网卡。如果没有其他程序（例如 Clash 的 TUN）在使用 Wintun 驱动，驱动也会一并删除。",
    positiveText: "删除",
    negativeText: "取消",
    onPositiveClick: () => {
      const c = service.client;
      if (c) void run(() => c.uninstallVnic());
    },
  });
}
</script>

<template>
  <section class="card vnic">
    <div class="head">
      <div class="kind-icon"><Cable :size="18" :stroke-width="1.8" /></div>
      <div class="title-block">
        <div class="title">
          VeNet 虚拟网卡
          <NTag size="small" :type="state.type" :bordered="false">{{ state.text }}</NTag>
        </div>
        <div class="sub">
          Wintun 虚拟网卡，供 TUN 接管使用（开发中）。
          <template v-if="v?.present">接口 {{ v.if_index ?? "—" }} · 驱动 {{ v.driver_version ?? "—" }}</template>
        </div>
      </div>
      <div class="actions">
        <NButton
          v-if="!v?.installed"
          size="small"
          type="primary"
          :disabled="!service.connected || !v?.can_manage || !v?.dll_path"
          :loading="busy"
          @click="install"
        >
          安装
        </NButton>
        <template v-else>
          <NButton v-if="!v.present" size="small" :disabled="!v.can_manage" :loading="busy" @click="run(() => service.client!.installVnic())">
            重新创建
          </NButton>
          <NButton size="small" quaternary type="error" :disabled="!v.can_manage" :loading="busy" @click="uninstall">删除</NButton>
        </template>
      </div>
    </div>
    <NAlert v-if="v?.error" type="error" :bordered="false" class="alert">{{ v.error }}</NAlert>
    <NAlert v-else-if="v && !v.dll_path" type="warning" :bordered="false" class="alert">
      找不到 wintun.dll，请把它放到 venet-core.exe 所在目录（VN-A401）。
    </NAlert>
    <NAlert v-else-if="v && !v.can_manage" type="info" :bordered="false" class="alert">
      内核以控制台模式运行且没有管理员权限，不能安装或删除虚拟网卡。安装并使用内核服务后即可操作。
    </NAlert>
  </section>
</template>

<style scoped>
.vnic {
  padding: 14px 16px;
  margin-bottom: 14px;
}
.head {
  display: flex;
  align-items: center;
  gap: 12px;
}
.kind-icon {
  color: var(--accent);
  display: flex;
}
.title-block {
  flex: 1;
  min-width: 0;
}
.title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
  font-size: 14px;
}
.sub {
  margin-top: 2px;
  font-size: 12px;
  color: var(--text-3);
}
.actions {
  display: flex;
  gap: 6px;
}
.alert {
  margin-top: 12px;
}
</style>
