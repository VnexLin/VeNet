//! Error codes shown to the user. Each code is documented in
//! `docs/ERRORS.md` (meaning, common causes, what to do); a test keeps the
//! two in sync.
//!
//! Format: `VN-<area><number>`.
//! - `T` takeover (why "接管网络" is on but not in effect)
//! - `A` control-API requests (adapters, settings)
//! - `S` service management done by the GUI (SCM, UAC)
//! - `C` GUI ↔ core connection (`C1xx` are produced by the GUI's TypeScript)
//!
//! Codes are stable: never renumber or reuse one; retire it in the docs instead.

use std::fmt;

/// Every code with a short title (the docs' heading).
pub const ALL: &[(&str, &str)] = &[
    (T_ENTRY_FAILED, "代理入口无法启动"),
    (T_ENTRY_ADDR, "代理入口端口无效"),
    (T_SYSPROXY_FAILED, "设置系统代理失败"),
    (T_SYSPROXY_OVERRIDDEN, "系统代理已被其他程序修改"),
    (T_SYSPROXY_BACKUP, "原代理设置未能保存，已撤销"),
    (T_VERGE_NOT_FOUND, "没有找到正在运行的 Clash Verge"),
    (T_MI_NOT_FOUND, "没有找到正在运行的 Clash Mi"),
    (T_CONTROLLER_UNREACHABLE, "无法连接指定的 Clash 控制接口"),
    (T_VERGE_RELOAD, "已写入 Clash Verge 扩展脚本，等待重新加载"),
    (T_VERGE_INJECT, "写入 Clash Verge 扩展脚本失败"),
    (T_GROUP_MISSING, "Clash 配置里没有 VeNet 策略组"),
    (T_TARGET_MISSING, "策略组里缺少目标成员"),
    (T_SELECT_FAILED, "切换策略组失败"),
    (T_KERNEL_MISSING, "找不到内置内核 mihomo.exe"),
    (T_KERNEL_CONFIG, "内置内核配置无效"),
    (T_KERNEL_CRASH, "内置内核反复退出"),
    (T_KERNEL_START, "内置内核启动失败"),
    (T_KERNEL_TUN_ADMIN, "TUN 需要内核服务"),
    (A_BAD_REQUEST, "请求无效"),
    (A_PORT, "端口超出范围"),
    (A_CONTROLLER, "Clash 控制接口地址无效"),
    (A_GROUP_EMPTY, "策略组名称为空"),
    (A_CONSOLE_ONLY, "仅控制台模式可用"),
    (A_ADAPTER_NOT_FOUND, "找不到网卡"),
    (A_REG_NOT_FOUND, "找不到注册项"),
    (A_ADAPTER_BLOCKED, "该网卡不能注册"),
    (A_METRIC_RANGE, "跃点数超出范围"),
    (A_ALREADY_REGISTERED, "网卡已经注册"),
    (A_NOT_ELEVATED, "内核没有管理员权限"),
    (A_METRIC_APPLY, "调整跃点数失败"),
    (A_METRIC_RESTORE, "恢复跃点数失败"),
    (A_NO_IPV4, "网卡没有可用的 IPv4 地址"),
    (A_ENUM_ADAPTERS, "枚举网卡失败"),
    (A_CONFIG_IO, "读写配置文件失败"),
    (A_VNIC_DLL, "无法加载 wintun.dll"),
    (A_VNIC_CREATE, "创建虚拟网卡失败"),
    (A_SUB_DOWNLOAD, "下载订阅失败"),
    (A_SUB_FORMAT, "订阅格式无效"),
    (A_SUB_NOT_FOUND, "找不到订阅"),
    (A_KERNEL_NOT_RUNNING, "内置内核没有运行"),
    (A_KERNEL_API, "内置内核控制接口出错"),
    (A_EXTEND_INVALID, "全局扩展无效"),
    (A_RULE_FORMAT, "规则格式无效"),
    (A_INTERNAL, "内核内部错误"),
    (S_CORE_MISSING, "找不到内核程序"),
    (S_QUERY, "查询服务状态失败"),
    (S_START, "启动服务失败"),
    (S_STOP, "停止服务失败"),
    (S_UAC_CANCELLED, "UAC 授权被取消"),
    (S_ELEVATE, "无法以管理员身份运行内核"),
    (S_INSTALL, "安装或删除服务失败"),
    (S_USER_SID, "获取当前用户 SID 失败"),
    (S_REFRESH_PROXY, "通知系统刷新代理设置失败"),
    (S_AUTOSTART, "设置开机自启失败"),
    (C_CONTROL_FILE, "读取控制文件失败"),
    (C_UNREACHABLE, "无法连接内核控制接口"),
    (C_TOKEN, "内核拒绝了访问令牌"),
    (C_HTTP, "内核返回了意外的响应"),
];

// --- T: takeover -----------------------------------------------------------
pub const T_ENTRY_FAILED: &str = "VN-T101";
pub const T_ENTRY_ADDR: &str = "VN-T102";
pub const T_SYSPROXY_FAILED: &str = "VN-T201";
pub const T_SYSPROXY_OVERRIDDEN: &str = "VN-T202";
pub const T_SYSPROXY_BACKUP: &str = "VN-T203";
pub const T_VERGE_NOT_FOUND: &str = "VN-T301";
pub const T_MI_NOT_FOUND: &str = "VN-T302";
pub const T_CONTROLLER_UNREACHABLE: &str = "VN-T303";
pub const T_VERGE_RELOAD: &str = "VN-T311";
pub const T_VERGE_INJECT: &str = "VN-T312";
pub const T_GROUP_MISSING: &str = "VN-T313";
pub const T_TARGET_MISSING: &str = "VN-T321";
pub const T_SELECT_FAILED: &str = "VN-T322";
pub const T_KERNEL_MISSING: &str = "VN-T401";
pub const T_KERNEL_CONFIG: &str = "VN-T402";
pub const T_KERNEL_CRASH: &str = "VN-T403";
pub const T_KERNEL_START: &str = "VN-T404";
pub const T_KERNEL_TUN_ADMIN: &str = "VN-T405";

// --- A: control-API requests -----------------------------------------------
pub const A_BAD_REQUEST: &str = "VN-A100";
pub const A_PORT: &str = "VN-A101";
pub const A_CONTROLLER: &str = "VN-A102";
pub const A_GROUP_EMPTY: &str = "VN-A103";
pub const A_CONSOLE_ONLY: &str = "VN-A104";
pub const A_ADAPTER_NOT_FOUND: &str = "VN-A201";
pub const A_REG_NOT_FOUND: &str = "VN-A202";
pub const A_ADAPTER_BLOCKED: &str = "VN-A203";
pub const A_METRIC_RANGE: &str = "VN-A204";
pub const A_ALREADY_REGISTERED: &str = "VN-A205";
pub const A_NOT_ELEVATED: &str = "VN-A206";
pub const A_METRIC_APPLY: &str = "VN-A207";
pub const A_METRIC_RESTORE: &str = "VN-A208";
pub const A_NO_IPV4: &str = "VN-A209";
pub const A_ENUM_ADAPTERS: &str = "VN-A210";
pub const A_CONFIG_IO: &str = "VN-A301";
pub const A_VNIC_DLL: &str = "VN-A401";
pub const A_VNIC_CREATE: &str = "VN-A402";
pub const A_SUB_DOWNLOAD: &str = "VN-A601";
pub const A_SUB_FORMAT: &str = "VN-A602";
pub const A_SUB_NOT_FOUND: &str = "VN-A603";
pub const A_KERNEL_NOT_RUNNING: &str = "VN-A611";
pub const A_KERNEL_API: &str = "VN-A612";
pub const A_EXTEND_INVALID: &str = "VN-A621";
pub const A_RULE_FORMAT: &str = "VN-A622";
pub const A_INTERNAL: &str = "VN-A500";

// --- S: service management (GUI) -------------------------------------------
pub const S_CORE_MISSING: &str = "VN-S101";
pub const S_QUERY: &str = "VN-S102";
pub const S_START: &str = "VN-S103";
pub const S_STOP: &str = "VN-S104";
pub const S_UAC_CANCELLED: &str = "VN-S201";
pub const S_ELEVATE: &str = "VN-S202";
pub const S_INSTALL: &str = "VN-S203";
pub const S_USER_SID: &str = "VN-S204";
pub const S_REFRESH_PROXY: &str = "VN-S301";
pub const S_AUTOSTART: &str = "VN-S302";

// --- C: GUI ↔ core connection ----------------------------------------------
pub const C_CONTROL_FILE: &str = "VN-C101";
/// Produced by the GUI (app/src/api/core.ts).
pub const C_UNREACHABLE: &str = "VN-C102";
/// Produced by the GUI (app/src/api/core.ts).
pub const C_TOKEN: &str = "VN-C103";
/// Produced by the GUI (app/src/api/core.ts).
pub const C_HTTP: &str = "VN-C104";

/// An error that carries a code. Put it into `anyhow` with `bail!(Coded::new(..))`
/// or `.context(Coded::new(..))`; the API finds it with [`code_of`].
#[derive(Debug, Clone)]
pub struct Coded {
    pub code: &'static str,
    pub message: String,
}

impl Coded {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Coded {}

/// `[VN-S103] 启动服务失败：…` — the form used where only a string can be
/// returned (Tauri commands, result files). The GUI splits it again.
pub fn tagged(code: &str, message: impl fmt::Display) -> String {
    format!("[{code}] {message}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_unique_and_well_formed() {
        let mut seen = std::collections::HashSet::new();
        for (code, title) in ALL {
            assert!(seen.insert(*code), "duplicate code {code}");
            assert!(!title.is_empty());
            let rest = code.strip_prefix("VN-").expect("VN- prefix");
            let (area, num) = rest.split_at(1);
            assert!(matches!(area, "T" | "A" | "S" | "C"), "{code}");
            assert!(
                num.len() == 3 && num.chars().all(|c| c.is_ascii_digit()),
                "{code}"
            );
        }
    }

    #[test]
    fn every_code_is_documented() {
        let doc = include_str!("../../../docs/ERRORS.md");
        for (code, _) in ALL {
            assert!(
                doc.contains(&format!("### {code}")),
                "{code} is missing from docs/ERRORS.md"
            );
        }
    }
}
