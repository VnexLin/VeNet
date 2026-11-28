// Switch on/off and mode changes, with the confirmations they need.
// Must be called from a component inside NDialogProvider / NMessageProvider.
import { h } from "vue";
import { useDialog, useMessage } from "naive-ui";
import { MODE_TEXT, useTakeoverStore } from "@/stores/takeover";
import { useServiceStore } from "@/stores/service";
import { formatProblem } from "@/utils/errors";
import type { Preflight, TakeoverMode } from "@/api/types";
import { errorMessage } from "@/utils/format";

export function useTakeoverActions() {
  const takeover = useTakeoverStore();
  const service = useServiceStore();
  const dialog = useDialog();
  const message = useMessage();

  function confirm(title: string, content: () => ReturnType<typeof h>, positiveText: string): Promise<boolean> {
    return new Promise((resolve) => {
      dialog.warning({
        title,
        content,
        style: "width: 520px",
        positiveText,
        negativeText: "取消",
        onPositiveClick: () => resolve(true),
        onNegativeClick: () => resolve(false),
        onClose: () => resolve(false),
        onMaskClick: () => resolve(false),
      });
    });
  }

  /** Before system / built-in mode takes over: ask the user to make sure nothing else does. */
  async function confirmSystemMode(builtin = false): Promise<boolean> {
    let pre: Preflight | null = null;
    try {
      pre = (await service.client?.preflight()) ?? null;
    } catch {
      pre = null;
    }
    let port = takeover.status?.port ?? 10823;
    let tun = false;
    if (builtin) {
      try {
        const k = await service.client?.kernel();
        if (k) {
          port = k.mixed_port;
          tun = k.tun;
        }
      } catch {
        /* keep defaults */
      }
    }
    const found: string[] = [];
    if (pre?.other_proxy) found.push(`系统代理当前由其他程序设置为 ${pre.other_proxy}`);
    if (pre?.tun_default_route) found.push(`系统默认出口是虚拟网卡 ${pre.tun_default_route}，可能有 TUN / VPN 正在接管流量`);
    if (pre?.clash_running)
      found.push(
        builtin
          ? "Clash 正在运行：请关闭它的 TUN 和系统代理，避免两个内核同时接管"
          : "Clash 正在运行，建议改用「Clash Verge」或「Clash Mi」模式",
      );

    return confirm(
      builtin ? "开启内置内核" : "开启系统模式",
      () =>
        h("div", { class: "dlg-note" }, [
          h(
            "p",
            { style: "margin:0 0 8px" },
            builtin
              ? `内置内核会运行 mihomo，按订阅的规则分流：走代理的流量发往节点，直连流量交给 VeNet 并线。接管方式：${tun ? "TUN 虚拟网卡" : `系统代理（127.0.0.1:${port}）`}。为避免冲突，请先确认：`
              : `系统模式会把 Windows 系统代理指向 VeNet（127.0.0.1:${port}），由 VeNet 直接把流量按连接分配到各张网卡。为避免冲突，请先确认：`,
          ),
          h("ul", { class: "dlg-list" }, [
            h("li", "已关闭其他代理软件的「系统代理」（如 Clash Verge、v2rayN、各类加速器），否则会互相覆盖；"),
            h("li", "已关闭其他 TUN / 虚拟网卡模式（如 Clash 的 TUN 模式、VPN、游戏加速器），否则流量会先被它们接管，VeNet 不会生效；"),
            h("li", "关闭接管或切换模式时，VeNet 会把系统代理恢复为现在的设置。"),
          ]),
          found.length
            ? h("div", { class: "dlg-found" }, [h("b", "检测到："), h("ul", { class: "dlg-list" }, found.map((f) => h("li", f)))])
            : h("div", { class: "muted", style: "margin-top:8px" }, "未检测到其他系统代理或 TUN。"),
        ]),
      "确认开启",
    );
  }

  function confirmVergeInjection(): Promise<boolean> {
    return confirm(
      "使用 Clash Verge 模式",
      () =>
        h("div", { class: "dlg-note" }, [
          h("p", { style: "margin:0 0 8px" }, "VeNet 将把联动代码写入 Clash Verge Rev 的「全局扩展脚本」（profiles\\Script.js）：Clash 先按自己的规则分流，原本直连的流量交给 VeNet 并线。"),
          h("ul", { class: "dlg-list" }, [
            h("li", "只在“接管网络”打开时写入；写入前会把原脚本逐字节备份（首次还会另存一份 Script.js.venet-backup，已有的不会覆盖）；"),
            h("li", "写入后需要在 Clash Verge 中重新加载配置（或重启 Clash Verge）一次；"),
            h("li", "关闭接管、切换模式、停止或删除 VeNet 服务时，自动还原原脚本；如果期间你改过脚本，只移除联动代码、保留你的修改。"),
          ]),
        ]),
      "写入并使用",
    );
  }

  async function needsConfirm(mode: TakeoverMode, enabling: boolean): Promise<boolean> {
    if (mode === "system" && enabling) return confirmSystemMode();
    if (mode === "builtin" && enabling) return confirmSystemMode(true);
    return true;
  }

  async function setEnabled(on: boolean) {
    try {
      if (on) {
        // Start the service first so the saved mode and the conflict check are known.
        await takeover.ensureCore();
        if (!(await needsConfirm(takeover.status?.mode ?? "system", true))) return;
      }
      await takeover.setEnabled(on);
      const s = takeover.status;
      if (on && s?.effective === "blocked") message.warning(s.problem ? formatProblem(s.problem) : "未能接管", { duration: 8000, closable: true });
    } catch (e) {
      message.error(errorMessage(e), { duration: 8000, closable: true });
    }
  }

  async function setMode(mode: TakeoverMode) {
    const s = takeover.status;
    if (!s || mode === s.mode) return;
    try {
      if (mode === "clash_verge" && !(await confirmVergeInjection())) return;
      if (mode === "system" && s.enabled && !(await confirmSystemMode())) return;
      if (mode === "builtin" && s.enabled && !(await confirmSystemMode(true))) return;
      await takeover.setMode(mode);
      const n = takeover.status;
      if (n?.enabled && n.effective === "blocked") message.warning(n.problem ? formatProblem(n.problem) : "未能接管", { duration: 8000, closable: true });
      else message.success(`已切换到${MODE_TEXT[mode]}`);
    } catch (e) {
      message.error(errorMessage(e), { duration: 8000, closable: true });
    }
  }

  return { setEnabled, setMode };
}
