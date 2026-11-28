// Register / enable / unregister adapters with confirmation dialogs.
// Must be called from a component inside NDialogProvider / NMessageProvider.
import { h, ref } from "vue";
import { NAlert, NCheckbox, NInputNumber, NSpace, useDialog, useMessage } from "naive-ui";
import { useAdaptersStore } from "@/stores/adapters";
import { useServiceStore } from "@/stores/service";
import type { ActionResult, AdapterEntry, RegisteredEntry } from "@/api/types";
import { formatMetric } from "@/utils/adapters";
import { errorMessage } from "@/utils/format";

export function useAdapterActions() {
  const store = useAdaptersStore();
  const service = useServiceStore();
  const dialog = useDialog();
  const message = useMessage();
  const busyId = ref<string | null>(null);

  function report(r: ActionResult) {
    const detail = r.details.length ? `：${r.details.join("；")}` : "";
    message.success(`${r.message}${detail}`, { duration: 6000 });
  }

  async function guarded(id: string, fn: () => Promise<ActionResult>) {
    busyId.value = id;
    try {
      report(await fn());
    } catch (e) {
      message.error(errorMessage(e), { duration: 8000, closable: true });
    } finally {
      busyId.value = null;
    }
  }

  function register(a: AdapterEntry) {
    const canMetric = !!store.view?.can_change_metric;
    const manage = ref(canMetric && a.kind === "usb_tether");
    const target = ref(500);
    dialog.create({
      title: `注册 ${a.name}`,
      style: "width: 480px",
      content: () =>
        h(NSpace, { vertical: true, size: 12 }, () => [
          h("div", { class: "dlg-desc" }, a.description),
          !a.recommended &&
            h(NAlert, { type: "warning", bordered: false, title: "这张网卡当前不满足推荐条件" }, () => a.reasons.join("；")),
          h(
            NCheckbox,
            { checked: manage.value, disabled: !canMetric, "onUpdate:checked": (v: boolean) => (manage.value = v) },
            () => "调高跃点数，让系统默认路由继续走其他网卡",
          ),
          manage.value &&
            h("div", { class: "dlg-row" }, [
              h("span", "跃点数"),
              h(NInputNumber, {
                value: target.value,
                min: 1,
                max: 9999,
                size: "small",
                style: "width: 120px",
                "onUpdate:value": (v: number | null) => (target.value = v ?? 500),
              }),
              h("span", { class: "muted" }, `当前 ${formatMetric(a.metric_v4)}`),
            ]),
          h(
            "div",
            { class: "dlg-note" },
            canMetric
              ? "手机 USB 共享插上后，Windows 常会把默认路由切到它，导致整机走手机流量。调高跃点数可以避免；删除注册或卸载服务时会恢复原值。"
              : "当前内核没有管理员权限（控制台调试模式），只能注册，不能调整跃点数。",
          ),
        ]),
      positiveText: "注册",
      negativeText: "取消",
      onPositiveClick: () => {
        void guarded(a.guid, () => store.register(a.guid, manage.value, target.value));
      },
    });
  }

  function unregister(r: RegisteredEntry) {
    const changes = r.metric_changes;
    dialog.warning({
      title: `删除注册 ${r.display_name}`,
      content: () =>
        h("div", { class: "dlg-note" }, [
          h("div", "这张网卡将不再参与并线，注册信息会被删除。"),
          changes.length
            ? h(
                "ul",
                { class: "dlg-list" },
                changes.map((c) =>
                  h("li", `${c.name} ${c.family === "v4" ? "IPv4" : "IPv6"} 跃点数恢复为 ${formatMetric(c.original)}`),
                ),
              )
            : h("div", { class: "muted" }, "VeNet 没有修改过它的跃点数。"),
        ]),
      positiveText: "删除",
      negativeText: "返回",
      onPositiveClick: () => {
        void guarded(r.id, () => store.unregister(r.id));
      },
    });
  }

  function setEnabled(r: RegisteredEntry, enabled: boolean) {
    void guarded(r.id, async () => {
      const c = service.client;
      if (!c) throw new Error("未连接内核");
      try {
        return await c.setAdapterEnabled(r.id, enabled);
      } finally {
        await store.refresh();
      }
    });
  }

  return { busyId, register, unregister, setEnabled };
}
