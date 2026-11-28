<script setup lang="ts">
// Registered adapters: add (register), enable/disable, delete (unregister).
import { computed } from "vue";
import { NButton, NDropdown, NSwitch, NTag } from "naive-ui";
import { Plus } from "@lucide/vue";
import { useAdaptersPolling } from "@/stores/adapters";
import { useServiceStore } from "@/stores/service";
import { useAdapterActions } from "@/composables/useAdapterActions";
import { KIND_ICON, KIND_LABEL, formatMetric } from "@/utils/adapters";

const store = useAdaptersPolling();
const service = useServiceStore();
const actions = useAdapterActions();

const registered = computed(() => store.view?.registered ?? []);
const candidates = computed(() => store.view?.adapters.filter((a) => !a.registered_id && !a.block_reason) ?? []);
const addOptions = computed(() =>
  candidates.value.map((a) => ({
    key: a.guid,
    label: `${a.name}（${KIND_LABEL[a.kind]}${a.recommended ? "，推荐" : a.up ? "，条件不足" : "，未连接"}）`,
  })),
);

function add(guid: string) {
  const a = candidates.value.find((x) => x.guid === guid);
  if (a) actions.register(a);
}
</script>

<template>
  <section class="card section">
    <div class="section-head">
      <div>
        <h2 class="card-title">网卡</h2>
        <p class="hint">参与并线的网卡。停用后保留注册但不再分配流量；删除会恢复 VeNet 改过的跃点数。全部停用或离线时自动使用在线的无线/以太网卡。</p>
      </div>
      <NDropdown trigger="click" :options="addOptions" :disabled="!service.connected || !addOptions.length" @select="add">
        <NButton size="small" type="primary" :disabled="!service.connected || !addOptions.length">
          <template #icon><Plus :size="14" /></template>
          添加网卡
        </NButton>
      </NDropdown>
    </div>

    <div v-if="registered.length" class="list">
      <div v-for="r in registered" :key="r.id" class="item">
        <component :is="KIND_ICON[r.kind]" :size="17" :stroke-width="1.8" class="icon" />
        <div class="info">
          <div class="name">
            {{ r.current?.name ?? r.display_name }}
            <NTag size="tiny" :type="r.current?.up ? 'success' : 'default'" :bordered="false">
              {{ r.current ? (r.current.up ? "在线" : "未连接") : "未插入" }}
            </NTag>
          </div>
          <div class="sub">
            {{ KIND_LABEL[r.kind] }} · 跃点数 {{ formatMetric(r.current?.metric_v4) }}
            <template v-if="r.manage_metric">（VeNet 管理，目标 {{ r.target_metric }}）</template>
          </div>
        </div>
        <label class="enable">
          <NSwitch size="small" :value="r.enabled" :loading="actions.busyId.value === r.id" @update:value="(v: boolean) => actions.setEnabled(r, v)" />
          {{ r.enabled ? "已启用" : "已停用" }}
        </label>
        <NButton size="small" quaternary type="error" :disabled="actions.busyId.value === r.id" @click="actions.unregister(r)">删除</NButton>
      </div>
    </div>
    <div v-else class="empty muted">
      {{ service.connected ? "还没有注册网卡，正在自动使用在线的无线/以太网卡。" : "连接内核后可管理网卡。" }}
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
  margin-bottom: 10px;
}
.hint {
  margin: 6px 0 0;
  font-size: 13px;
  color: var(--text-2);
  line-height: 1.6;
}
.item {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 10px 0;
  border-top: 1px solid var(--border);
}
.icon {
  color: var(--accent);
  flex-shrink: 0;
}
.info {
  flex: 1;
  min-width: 0;
}
.name {
  display: flex;
  align-items: center;
  gap: 8px;
  font-weight: 600;
  font-size: 13.5px;
}
.sub {
  margin-top: 2px;
  font-size: 12px;
  color: var(--text-3);
}
.enable {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12.5px;
  color: var(--text-2);
  width: 92px;
}
.empty {
  padding: 12px 0 2px;
  font-size: 13px;
}
</style>
