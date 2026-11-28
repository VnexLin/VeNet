// Service actions with confirmation dialogs and result messages.
// Must be called from a component inside NDialogProvider / NMessageProvider.
import { h, ref } from "vue";
import { NCheckbox, NSpace, useDialog, useMessage } from "naive-ui";
import { useServiceStore } from "@/stores/service";
import { errorMessage } from "@/utils/format";
import type { CommandResult } from "@/api/types";

export function useServiceActions() {
  const service = useServiceStore();
  const dialog = useDialog();
  const message = useMessage();

  function report(r: CommandResult) {
    if (r.ok) message.success(r.message, { duration: 5000 });
    else message.error(r.message, { duration: 8000, closable: true });
  }

  async function guarded(fn: () => Promise<CommandResult | void>, okText?: string) {
    try {
      const r = await fn();
      if (r) report(r);
      else if (okText) message.success(okText);
    } catch (e) {
      message.error(errorMessage(e), { duration: 8000, closable: true });
    }
  }

  function install() {
    const autoStart = ref(true);
    const reinstall = service.installed;
    dialog.create({
      title: reinstall ? "重新安装内核服务" : "安装内核服务",
      content: () =>
        h(NSpace, { vertical: true, size: 12 }, () => [
          h(
            "div",
            { style: "line-height:1.7" },
            reinstall
              ? "将使用当前目录下的 venet-core.exe 更新服务配置并重启服务。需要管理员授权。"
              : "将注册 Windows 服务 VeNetCore（以 SYSTEM 身份运行），并只允许你和管理员读取它的访问令牌。接下来会弹出 UAC 授权窗口。",
          ),
          service.health?.mode === "console"
            ? h(
                "div",
                { style: "line-height:1.7;color:var(--warn)" },
                "注意：调试内核正在运行并占用控制端口，服务会安装但不会启动。关闭调试内核后再启动服务。",
              )
            : null,
          h(NCheckbox, { checked: autoStart.value, "onUpdate:checked": (v: boolean) => (autoStart.value = v) }, () => "开机自动启动"),
        ]),
      positiveText: reinstall ? "重新安装" : "安装",
      negativeText: "取消",
      onPositiveClick: () => {
        void guarded(() => service.install(autoStart.value));
      },
    });
  }

  function uninstall() {
    const purge = ref(false);
    dialog.warning({
      title: "删除内核服务",
      content: () =>
        h(NSpace, { vertical: true, size: 12 }, () => [
          h(
            "div",
            { style: "line-height:1.7" },
            "将停止并删除 VeNetCore 服务：先关闭接管、恢复原来的系统代理，删除所有网卡注册并恢复跃点数。之后需要重新安装才能使用。需要管理员授权。",
          ),
          h(
            NCheckbox,
            { checked: purge.value, "onUpdate:checked": (v: boolean) => (purge.value = v) },
            () => "同时删除配置、令牌和日志（%ProgramData%\\VeNet）",
          ),
        ]),
      positiveText: "删除",
      negativeText: "取消",
      onPositiveClick: () => {
        void guarded(() => service.uninstall(purge.value));
      },
    });
  }

  const start = () => guarded(() => service.startService(), "已发送启动请求");
  const stop = () => {
    dialog.warning({
      title: "停止内核服务",
      content: "停止后，经过 VeNet 的连接会中断。确定停止吗？",
      positiveText: "停止",
      negativeText: "取消",
      onPositiveClick: () => {
        void guarded(() => service.stopService(), "已发送停止请求");
      },
    });
  };

  return { install, uninstall, start, stop };
}
