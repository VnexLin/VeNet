<script setup lang="ts">
import { computed, ref, watch } from "vue";
import {
  NAlert,
  NButton,
  NCheckbox,
  NCheckboxGroup,
  NDrawer,
  NDrawerContent,
  NInput,
  NInputNumber,
  NSpace,
  useMessage,
} from "naive-ui";
import { Copy } from "@lucide/vue";
import type { RegisteredEntry } from "@/api/types";
import { generateMihomo } from "@/utils/mihomo";
import { errorMessage } from "@/utils/format";

const props = defineProps<{ registered: RegisteredEntry[] }>();
const show = defineModel<boolean>("show", { required: true });
const message = useMessage();

const online = computed(() => props.registered.filter((r) => r.current?.up).map((r) => r.current!.name));
const selected = ref<string[]>([]);
watch(
  [show, online],
  ([open]) => {
    if (open) selected.value = selected.value.filter((n) => online.value.includes(n));
    if (open && selected.value.length === 0) selected.value = [...online.value];
  },
  { immediate: true },
);

const proxiesText = ref("");
const directUrl = ref("http://connectivitycheck.platform.hicloud.com/generate_204");
const proxyUrl = ref("https://www.gstatic.com/generate_204");
const interval = ref(300);

const result = computed(() => {
  try {
    return {
      ok: true as const,
      ...generateMihomo({
        interfaces: selected.value,
        proxiesText: proxiesText.value,
        directUrl: directUrl.value,
        proxyUrl: proxyUrl.value,
        intervalSecs: interval.value || 300,
      }),
    };
  } catch (e) {
    return { ok: false as const, error: errorMessage(e) };
  }
});

async function copy() {
  if (!result.value.ok) return;
  try {
    await navigator.clipboard.writeText(result.value.yaml);
    message.success("已复制到剪贴板");
  } catch (e) {
    message.error(`复制失败：${errorMessage(e)}`);
  }
}
</script>

<template>
  <NDrawer v-model:show="show" :width="640" placement="right">
    <NDrawerContent title="生成 Mihomo 并线配置" closable :native-scrollbar="false">
      <p class="intro">
        M0 原型：不经过 VeNet 内核，直接让 mihomo 按连接把流量分到多张网卡。生成的内容只显示在这里，不会写入任何文件。
      </p>

      <div class="field">
        <div class="label">参与并线的网卡（当前名称）</div>
        <NCheckboxGroup v-if="online.length" v-model:value="selected">
          <NSpace>
            <NCheckbox v-for="n in online" :key="n" :value="n" :label="n" />
          </NSpace>
        </NCheckboxGroup>
        <div v-else class="muted">没有在线的已注册网卡。请先在网卡页注册。</div>
      </div>

      <div class="field">
        <div class="label">代理节点（可选）</div>
        <NInput
          v-model:value="proxiesText"
          type="textarea"
          :autosize="{ minRows: 4, maxRows: 10 }"
          placeholder="粘贴订阅中的 proxies: 段落（或整份配置）。每个节点会按网卡各复制一份。"
          class="mono-input"
        />
      </div>

      <div class="row">
        <div class="field grow">
          <div class="label">直连健康检查地址</div>
          <NInput v-model:value="directUrl" size="small" />
        </div>
        <div class="field grow">
          <div class="label">代理健康检查地址</div>
          <NInput v-model:value="proxyUrl" size="small" />
        </div>
        <div class="field">
          <div class="label">间隔（秒）</div>
          <NInputNumber v-model:value="interval" size="small" :min="30" :max="3600" style="width: 110px" />
        </div>
      </div>

      <NAlert v-if="!result.ok" type="error" :bordered="false" class="block">{{ result.error }}</NAlert>
      <template v-else>
        <NAlert v-for="w in result.warnings" :key="w" type="warning" :bordered="false" class="block">{{ w }}</NAlert>
        <div class="output-head">
          <span class="label">配置片段{{ result.nodeCount ? `（${result.nodeCount} 个节点）` : "" }}</span>
          <NButton size="small" secondary @click="copy">
            <template #icon><Copy :size="14" /></template>
            复制
          </NButton>
        </div>
        <pre class="output selectable">{{ result.yaml }}</pre>
      </template>

      <p class="muted foot">
        验收方法：在 mihomo 面板的连接页看到两个出口都有流量，用多线程下载测速，总速度明显超过单条线路。
      </p>
    </NDrawerContent>
  </NDrawer>
</template>

<style scoped>
.intro {
  margin: 0 0 18px;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.7;
}
.field {
  margin-bottom: 14px;
}
.row {
  display: flex;
  gap: 12px;
}
.grow {
  flex: 1;
  min-width: 0;
}
.label {
  font-size: 12.5px;
  color: var(--text-2);
  margin-bottom: 6px;
}
.block {
  margin-bottom: 10px;
}
.output-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin: 6px 0 8px;
}
.output {
  margin: 0;
  padding: 14px 16px;
  border-radius: 10px;
  background: var(--bg);
  border: 1px solid var(--border);
  font-family: var(--font-mono);
  font-size: 12px;
  line-height: 1.6;
  white-space: pre;
  overflow: auto;
  max-height: 420px;
}
.foot {
  margin-top: 14px;
  font-size: 12.5px;
}
.mono-input :deep(textarea) {
  font-family: var(--font-mono);
  font-size: 12px;
}
</style>
