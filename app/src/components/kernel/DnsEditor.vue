<script setup lang="ts">
// Full DNS override for the built-in kernel (mihomo dns options), like Clash Verge's DNS settings.
import { reactive, ref, watch } from "vue";
import { NButton, NInput, NModal, NSelect, NSwitch } from "naive-ui";
import type { DnsOverride } from "@/api/types";

const props = defineProps<{ show: boolean; value: DnsOverride; saving?: boolean }>();
const emit = defineEmits<{ close: []; save: [dns: DnsOverride] }>();

type ListKey =
  | "default_nameservers"
  | "nameservers"
  | "fallback"
  | "proxy_server_nameservers"
  | "direct_nameservers"
  | "fake_ip_filter"
  | "fallback_ipcidr"
  | "fallback_domain";
type LineKey = "nameserver_policy" | "hosts";
const LIST_KEYS: ListKey[] = [
  "default_nameservers",
  "nameservers",
  "fallback",
  "proxy_server_nameservers",
  "direct_nameservers",
  "fake_ip_filter",
  "fallback_ipcidr",
  "fallback_domain",
];
const LINE_KEYS: LineKey[] = ["nameserver_policy", "hosts"];

const d = reactive<DnsOverride>({ ...props.value });
const lists = reactive<Record<ListKey, string>>({} as Record<ListKey, string>);
const lines = reactive<Record<LineKey, string>>({} as Record<LineKey, string>);
const error = ref<string | null>(null);

function load() {
  Object.assign(d, props.value);
  for (const k of LIST_KEYS) lists[k] = props.value[k].join(", ");
  for (const k of LINE_KEYS) lines[k] = props.value[k].join("\n");
  error.value = null;
}
watch(
  () => props.show,
  (s) => s && load(),
  { immediate: true },
);

const split = (t: string, re: RegExp) =>
  t
    .split(re)
    .map((s) => s.trim())
    .filter(Boolean);

function save() {
  const out: DnsOverride = { ...d };
  for (const k of LIST_KEYS) out[k] = split(lists[k], /[,\n，]/);
  for (const k of LINE_KEYS) out[k] = split(lines[k], /\n/);
  const bad = [...out.nameserver_policy, ...out.hosts].find((l) => !/^[^=]+=.+$/.test(l));
  if (bad) {
    error.value = `格式应为 域名=值1;值2：${bad}`;
    return;
  }
  if (out.respect_rules && !out.proxy_server_nameservers.length) {
    error.value = "开启“遵循路由规则”时必须填写“代理节点 DNS”，否则 mihomo 无法解析节点域名";
    return;
  }
  if (!out.nameservers.length) {
    error.value = "至少需要一个域名服务器";
    return;
  }
  error.value = null;
  emit("save", out);
}

const FALLBACK_EXAMPLE = "https://dns.google/dns-query, https://cloudflare-dns.com/dns-query";

const modeOptions = [
  { label: "fake-ip", value: "fake-ip" },
  { label: "redir-host", value: "redir-host" },
];
const filterModeOptions = [
  { label: "blacklist（过滤列表里的域名不用 Fake IP）", value: "blacklist" },
  { label: "whitelist（只有列表里的域名用 Fake IP）", value: "whitelist" },
  { label: "rule", value: "rule" },
];
</script>

<template>
  <NModal
    :show="show"
    preset="card"
    title="DNS 覆写"
    style="width: min(760px, 94vw)"
    :mask-closable="false"
    @update:show="(v: boolean) => !v && emit('close')"
  >
    <div class="scroll">
      <div class="row head">
        <div>
          <div class="t">启用 DNS 覆写</div>
          <div class="muted s">开启后用下面的设置替换订阅里的 dns 和 hosts；关闭则使用订阅自带的设置</div>
        </div>
        <NSwitch v-model:value="d.enabled" />
      </div>

      <fieldset :disabled="!d.enabled" :class="{ dim: !d.enabled }">
        <h4>基本</h4>
        <div class="row">
          <div class="t">DNS 监听地址<div class="muted s">留空表示不对外提供 DNS（TUN 模式下由 TUN 接管 53 端口）</div></div>
          <NInput v-model:value="d.listen" size="small" placeholder=":53 或 127.0.0.1:1053" class="w" />
        </div>
        <div class="row">
          <div class="t">增强模式</div>
          <NSelect v-model:value="d.enhanced_mode" :options="modeOptions" size="small" class="w" />
        </div>
        <template v-if="d.enhanced_mode === 'fake-ip'">
          <div class="row">
            <div class="t">Fake IP 范围</div>
            <NInput v-model:value="d.fake_ip_range" size="small" class="w" />
          </div>
          <div class="row">
            <div class="t">Fake IP 范围（IPv6）<div class="muted s">留空表示不设置</div></div>
            <NInput v-model:value="d.fake_ip_range6" size="small" placeholder="fdfe:dcba:9876::1/64" class="w" />
          </div>
          <div class="row">
            <div class="t">Fake IP 过滤模式</div>
            <NSelect v-model:value="d.fake_ip_filter_mode" :options="filterModeOptions" size="small" class="w wide" />
          </div>
        </template>
        <div class="row">
          <div class="t">IPv6<div class="muted s">启用 IPv6 DNS 解析</div></div>
          <NSwitch v-model:value="d.ipv6" />
        </div>
        <div class="row">
          <div class="t">优先使用 HTTP/3<div class="muted s">DoH 使用 HTTP/3 协议</div></div>
          <NSwitch v-model:value="d.prefer_h3" />
        </div>
        <div class="row">
          <div class="t">遵循路由规则<div class="muted s">DNS 连接按规则走代理或直连（需要填写代理节点 DNS）</div></div>
          <NSwitch v-model:value="d.respect_rules" />
        </div>
        <div class="row">
          <div class="t">使用 Hosts<div class="muted s">用下方 Hosts 设置解析域名</div></div>
          <NSwitch v-model:value="d.use_hosts" />
        </div>
        <div class="row">
          <div class="t">使用系统 Hosts<div class="muted s">用系统 hosts 文件解析域名</div></div>
          <NSwitch v-model:value="d.use_system_hosts" />
        </div>
        <div class="row">
          <div class="t">直连域名服务器遵循策略<div class="muted s">直连域名服务器也按“域名服务器策略”选择</div></div>
          <NSwitch v-model:value="d.direct_nameserver_follow_policy" />
        </div>

        <h4>服务器（用逗号或换行分隔）</h4>
        <div class="field">
          <span class="t">默认域名服务器<span class="muted s">用于解析下面 DoH / DoT 服务器的域名，用普通 IP</span></span>
          <NInput v-model:value="lists.default_nameservers" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" />
        </div>
        <div class="field">
          <span class="t">域名服务器</span>
          <NInput v-model:value="lists.nameservers" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" />
        </div>
        <div class="field">
          <span class="t">回退服务器<span class="muted s">留空表示不使用回退</span></span>
          <NInput v-model:value="lists.fallback" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" :placeholder="FALLBACK_EXAMPLE" />
        </div>
        <div class="field">
          <span class="t">代理节点 DNS<span class="muted s">只用于解析代理节点的域名</span></span>
          <NInput v-model:value="lists.proxy_server_nameservers" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" />
        </div>
        <div class="field">
          <span class="t">直连域名服务器<span class="muted s">直连出口使用，支持 system 关键字</span></span>
          <NInput v-model:value="lists.direct_nameservers" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" placeholder="system, 223.6.6.6" />
        </div>
        <div v-if="d.enhanced_mode === 'fake-ip'" class="field">
          <span class="t">Fake IP 过滤<span class="muted s">按过滤模式决定这些域名是否使用 Fake IP</span></span>
          <NInput v-model:value="lists.fake_ip_filter" type="textarea" size="small" :autosize="{ minRows: 2, maxRows: 6 }" class="mono" />
        </div>
        <div class="field">
          <span class="t">域名服务器策略<span class="muted s">每行一条：域名=服务器1;服务器2</span></span>
          <NInput v-model:value="lines.nameserver_policy" type="textarea" size="small" :autosize="{ minRows: 2, maxRows: 6 }" class="mono" placeholder="+.bing.com=223.5.5.5;223.6.6.6" />
        </div>

        <template v-if="lists.fallback.trim()">
          <h4>回退过滤（只在填写了回退服务器时生效）</h4>
          <div class="row">
            <div class="t">GeoIP 过滤<div class="muted s">解析结果不在下面的国家时改用回退服务器</div></div>
            <NSwitch v-model:value="d.fallback_geoip" />
          </div>
          <div class="row">
            <div class="t">GeoIP 国家代码</div>
            <NInput v-model:value="d.fallback_geoip_code" size="small" class="w narrow" />
          </div>
          <div class="field">
            <span class="t">回退 IP CIDR<span class="muted s">解析结果在这些网段时改用回退服务器</span></span>
            <NInput v-model:value="lists.fallback_ipcidr" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" placeholder="240.0.0.0/4, 0.0.0.0/32" />
          </div>
          <div class="field">
            <span class="t">回退域名<span class="muted s">这些域名直接用回退服务器</span></span>
            <NInput v-model:value="lists.fallback_domain" type="textarea" size="small" :autosize="{ minRows: 1, maxRows: 4 }" class="mono" placeholder="+.google.com, +.youtube.com" />
          </div>
        </template>

        <h4>Hosts</h4>
        <div class="field">
          <span class="t">Hosts<span class="muted s">每行一条：域名=IP，多个用分号；也可以写成 域名=另一个域名</span></span>
          <NInput v-model:value="lines.hosts" type="textarea" size="small" :autosize="{ minRows: 2, maxRows: 6 }" class="mono" placeholder="*.clash.dev=127.0.0.1&#10;test.com=1.1.1.1;2.2.2.2" />
        </div>
      </fieldset>
    </div>
    <template #footer>
      <div class="footer">
        <span v-if="error" class="err">{{ error }}</span>
        <NButton size="small" @click="emit('close')">取消</NButton>
        <NButton size="small" type="primary" :loading="saving" @click="save">保存并应用</NButton>
      </div>
    </template>
  </NModal>
</template>

<style scoped>
.scroll {
  max-height: 64vh;
  overflow: auto;
  padding-right: 4px;
}
fieldset {
  border: 0;
  padding: 0;
  margin: 0;
  min-width: 0;
}
.dim {
  opacity: 0.5;
}
h4 {
  margin: 18px 0 8px;
  font-size: 13px;
}
.row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  gap: 16px;
  padding: 7px 0;
  font-size: 13px;
}
.row.head {
  padding-top: 0;
}
.t {
  font-size: 13px;
}
.s {
  display: block;
  font-size: 11.5px;
  margin-top: 2px;
}
.w {
  width: 260px;
  flex-shrink: 0;
}
.w.wide {
  width: 340px;
}
.w.narrow {
  width: 100px;
}
.field {
  display: flex;
  flex-direction: column;
  gap: 4px;
  margin: 8px 0;
}
.footer {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  gap: 8px;
}
.err {
  margin-right: auto;
  color: var(--err);
  font-size: 12.5px;
}
</style>
