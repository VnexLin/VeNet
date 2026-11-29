//! `venet-core.exe` — the VeNet core.
//!
//! Sub-commands:
//! - `service`   — entry point used by the Windows SCM (never run by hand).
//! - `run`       — run the core in the foreground (development / debugging).
//! - `install`   — register the Windows service. Needs administrator rights;
//!   the GUI launches it through a UAC prompt.
//! - `uninstall` — unregister the service (optionally delete all data).
//!   Needs administrator rights.

mod adapters;
mod api;
mod clash_script;
mod config;
mod conntrack;
mod dialer;
mod dns;
mod enhance;
mod install;
mod kernel;
mod logging;
mod mihomo;
mod netif;
mod outbound;
mod panel;
mod profile;
mod proxy;
mod runtime;
mod service;
mod subs;
mod sysproxy;
mod takeover;
mod vnic;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use venet_common::api::CommandResult;

#[derive(Parser)]
#[command(name = "venet-core", version, about = "VeNet 网络并线内核")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Started by the Service Control Manager. Do not run manually.
    Service,
    /// Run in the foreground; logs go to the console. Ctrl+C stops it.
    Run {
        /// Data directory (defaults to %ProgramData%\VeNet or $VENET_DATA_DIR).
        #[arg(long)]
        data_dir: Option<PathBuf>,
    },
    /// Register (or update) the VeNet Windows service. Requires administrator.
    Install {
        /// SID of the user allowed to read the control token and start/stop the service.
        #[arg(long)]
        user_sid: Option<String>,
        /// Start automatically at boot (otherwise: manual start).
        #[arg(long)]
        auto_start: bool,
        /// Do not start the service after installing.
        #[arg(long)]
        no_start: bool,
        /// Write a JSON result here (used by the GUI).
        #[arg(long)]
        result_file: Option<PathBuf>,
    },
    /// Stop and remove the VeNet Windows service. Requires administrator.
    Uninstall {
        /// Also delete %ProgramData%\VeNet (config, token, logs).
        #[arg(long)]
        purge: bool,
        /// Write a JSON result here (used by the GUI).
        #[arg(long)]
        result_file: Option<PathBuf>,
    },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Command::Service => match service::run_dispatcher() {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("venet-core service: {e:#}");
                eprintln!("此命令只能由 Windows 服务管理器调用；调试请使用 `venet-core run`。");
                ExitCode::FAILURE
            }
        },
        Command::Run { data_dir } => {
            if let Some(dir) = data_dir {
                let dir = std::path::absolute(&dir).unwrap_or(dir);
                // SAFETY: single-threaded at this point; nothing else reads the environment yet.
                unsafe { std::env::set_var(venet_common::paths::DATA_DIR_ENV, dir) };
            }
            match runtime::run_console() {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("venet-core: {e:#}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Install {
            user_sid,
            auto_start,
            no_start,
            result_file,
        } => finish(
            install::install(install::InstallOptions {
                user_sid,
                auto_start,
                start: !no_start,
            }),
            result_file,
        ),
        Command::Uninstall { purge, result_file } => finish(
            install::uninstall(install::UninstallOptions { purge }),
            result_file,
        ),
    }
}

/// Prints the outcome of a one-shot command, writes the result file and maps to an exit code.
fn finish(result: anyhow::Result<String>, result_file: Option<PathBuf>) -> ExitCode {
    let (ok, message) = match result {
        Ok(msg) => (true, msg),
        Err(e) => (false, format!("{e:#}")),
    };
    if ok {
        println!("{message}");
    } else {
        eprintln!("{message}");
    }
    if let Some(path) = result_file {
        let body = serde_json::to_string(&CommandResult { ok, message }).unwrap_or_default();
        if let Err(e) = std::fs::write(&path, body) {
            eprintln!("写入结果文件 {} 失败：{e}", path.display());
        }
    }
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
