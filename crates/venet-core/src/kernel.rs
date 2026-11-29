//! Runs the bundled mihomo (third_party/mihomo) as a child of the core.
//!
//! - The core writes `<data>\mihomo\config.yaml` (see `profile.rs`), checks it
//!   with `mihomo -t`, then starts `mihomo -d <data>\mihomo -f config.yaml`
//!   without a console window. Output lines go to VeNet's log (target `mihomo`).
//! - The child is put in a job object that kills it when the core exits, so
//!   it never outlives VeNet (its TUN adapter and routes disappear with it).
//! - [`Kernel::ensure`] is called by the takeover loop every few seconds: it
//!   (re)starts mihomo when the config changed or the process died, with a
//!   crash-loop guard. [`Kernel::stop`] ends it.
//!
//! mihomo needs administrator / SYSTEM rights only for TUN.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use serde::Serialize;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::{Mutex, oneshot, watch};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
    SetInformationJobObject,
};

const EXE_NAME: &str = "mihomo.exe";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Named pipe of the bundled mihomo's controller. The name carries a hash
/// of the data directory, so a debug core and the installed service never
/// share a pipe.
pub fn controller_pipe() -> String {
    let dir = venet_common::paths::data_dir()
        .display()
        .to_string()
        .to_lowercase();
    // FNV-1a: stable across runs and builds.
    let mut h: u32 = 0x811c_9dc5;
    for b in dir.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!(r"\\.\pipe\venet-mihomo-{h:08x}")
}
/// More restarts than this within [`RESTART_WINDOW`] → give up until the config changes.
const MAX_RESTARTS: usize = 3;
const RESTART_WINDOW: Duration = Duration::from_secs(120);

/// Where mihomo.exe is looked for, in order.
pub fn exe_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        v.push(exe.with_file_name(EXE_NAME));
    }
    if cfg!(debug_assertions) {
        v.push(
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(r"..\..\third_party\mihomo")
                .join(EXE_NAME),
        );
    }
    v
}

pub fn find_exe() -> Option<PathBuf> {
    exe_candidates()
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| std::path::absolute(&p).unwrap_or(p))
}

/// mihomo's working directory (config, rule sets, geodata, cache).
pub fn work_dir() -> PathBuf {
    venet_common::paths::data_dir().join("mihomo")
}

fn hidden(cmd: &mut tokio::process::Command) -> &mut tokio::process::Command {
    cmd.creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .kill_on_drop(true)
}

/// `mihomo -t`: Ok(Ok(())) when the config is valid, Ok(Err(output)) when
/// mihomo rejects it.
pub fn test_config(exe: &Path, dir: &Path, file: &Path) -> anyhow::Result<Result<(), String>> {
    let out = std::process::Command::new(exe)
        .args(["-t", "-d"])
        .arg(dir)
        .arg("-f")
        .arg(file)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("运行 {} 失败", exe.display()))?;
    if out.status.success() {
        return Ok(Ok(()));
    }
    let text =
        String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
    // The last few lines carry the reason.
    let tail: Vec<&str> = text.lines().rev().take(4).collect();
    Ok(Err(tail.into_iter().rev().collect::<Vec<_>>().join(" | ")))
}

use std::os::windows::process::CommandExt as _;

pub fn version(exe: &Path) -> Option<String> {
    let out = std::process::Command::new(exe)
        .arg("-v")
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    // "Mihomo Meta v1.19.34 windows amd64 with go… "
    text.split_whitespace()
        .find(|w| w.starts_with('v') && w[1..].starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_string)
}

/// Job object that kills its processes when the last handle closes.
struct Job(HANDLE);

unsafe impl Send for Job {}
unsafe impl Sync for Job {}

impl Job {
    fn new() -> anyhow::Result<Self> {
        unsafe {
            let h = CreateJobObjectW(None, None).context("创建作业对象失败")?;
            let job = Job(h);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(
                h,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const std::ffi::c_void,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
            .context("设置作业对象失败")?;
            Ok(job)
        }
    }

    fn assign(&self, child: &tokio::process::Child) -> anyhow::Result<()> {
        let raw = child.raw_handle().context("子进程句柄不可用")?;
        unsafe { AssignProcessToJobObject(self.0, HANDLE(raw)) }.context("加入作业对象失败")
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct KernelStatus {
    /// mihomo.exe was found.
    pub exe_found: bool,
    pub exe_path: Option<String>,
    pub version: Option<String>,
    pub running: bool,
    pub pid: Option<u32>,
    pub uptime_secs: Option<u64>,
    /// Restarts after unexpected exits in the last two minutes.
    pub recent_restarts: usize,
    pub last_exit: Option<String>,
}

struct Running {
    pid: u32,
    started: Instant,
    config: String,
    kill: Option<oneshot::Sender<()>>,
    exited: watch::Receiver<Option<String>>,
    _job: Job,
}

#[derive(Default)]
struct Inner {
    running: Option<Running>,
    restarts: VecDeque<Instant>,
    last_exit: Option<String>,
    /// Config that crash-looped; not retried until it changes.
    gave_up_on: Option<String>,
    version: Option<String>,
}

/// Why `ensure` could not get mihomo running; mapped to takeover problems.
#[derive(Debug)]
pub enum EnsureError {
    NotFound(String),
    BadConfig(String),
    Crashed(String),
    Other(anyhow::Error),
}

pub struct Kernel {
    dir: PathBuf,
    inner: Mutex<Inner>,
}

impl Default for Kernel {
    fn default() -> Self {
        Self::new()
    }
}

impl Kernel {
    pub fn new() -> Self {
        Self::with_dir(work_dir())
    }

    pub fn with_dir(dir: PathBuf) -> Self {
        Self {
            dir,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub async fn status(&self) -> KernelStatus {
        let mut inner = self.inner.lock().await;
        let exe = find_exe();
        if inner.version.is_none()
            && let Some(e) = exe.clone()
        {
            inner.version = tokio::task::spawn_blocking(move || version(&e))
                .await
                .ok()
                .flatten();
        }
        let alive = inner
            .running
            .as_ref()
            .filter(|r| r.exited.borrow().is_none());
        let now = Instant::now();
        KernelStatus {
            exe_found: exe.is_some(),
            exe_path: exe.map(|p| p.display().to_string()),
            version: inner.version.clone(),
            running: alive.is_some(),
            pid: alive.map(|r| r.pid),
            uptime_secs: alive.map(|r| r.started.elapsed().as_secs()),
            recent_restarts: inner
                .restarts
                .iter()
                .filter(|t| now.duration_since(**t) < RESTART_WINDOW)
                .count(),
            last_exit: inner.last_exit.clone(),
        }
    }

    /// Makes mihomo run with `config` (restarting it when the config changed
    /// or it exited).
    pub async fn ensure(&self, config: &str) -> Result<(), EnsureError> {
        let mut inner = self.inner.lock().await;
        if let Some(r) = &inner.running {
            let exit = r.exited.borrow().clone();
            match exit {
                None if r.config == config => return Ok(()),
                None => {
                    tracing::info!("mihomo 配置已变化，正在重启");
                    Self::kill(&mut inner).await;
                }
                Some(why) => {
                    tracing::warn!("mihomo 意外退出：{why}");
                    inner.last_exit = Some(why);
                    inner.running = None;
                    let now = Instant::now();
                    inner.restarts.push_back(now);
                    while inner
                        .restarts
                        .front()
                        .is_some_and(|t| now.duration_since(*t) > RESTART_WINDOW)
                    {
                        inner.restarts.pop_front();
                    }
                    if inner.restarts.len() > MAX_RESTARTS {
                        inner.gave_up_on = Some(config.to_string());
                    }
                }
            }
        }
        if inner.gave_up_on.as_deref() == Some(config) {
            return Err(EnsureError::Crashed(format!(
                "mihomo 在两分钟内反复退出，已停止重试（最后一次：{}）。修改设置或订阅后会再次尝试",
                inner.last_exit.clone().unwrap_or_default()
            )));
        }
        inner.gave_up_on = None;

        let exe = find_exe().ok_or_else(|| {
            EnsureError::NotFound(format!(
                "找不到 mihomo.exe（查找位置：{}）",
                exe_candidates()
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("；")
            ))
        })?;
        let dir = self.dir.clone();
        let file = dir.join("config.yaml");
        let (exe2, dir2, file2, text) =
            (exe.clone(), dir.clone(), file.clone(), config.to_string());
        let checked = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(&dir2)
                .with_context(|| format!("创建 {} 失败", dir2.display()))?;
            std::fs::write(&file2, text)
                .with_context(|| format!("写入 {} 失败", file2.display()))?;
            test_config(&exe2, &dir2, &file2)
        })
        .await
        .map_err(|e| EnsureError::Other(e.into()))?
        .map_err(EnsureError::Other)?;
        if let Err(why) = checked {
            return Err(EnsureError::BadConfig(why));
        }

        let running = Self::spawn(&exe, &dir, &file, config)
            .await
            .map_err(EnsureError::Other)?;
        tracing::info!(pid = running.pid, "mihomo 已启动");
        inner.running = Some(running);
        Ok(())
    }

    async fn spawn(exe: &Path, dir: &Path, file: &Path, config: &str) -> anyhow::Result<Running> {
        let job = Job::new()?;
        let mut cmd = tokio::process::Command::new(exe);
        hidden(&mut cmd)
            .arg("-d")
            .arg(dir)
            .arg("-f")
            .arg(file)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cmd
            .spawn()
            .with_context(|| format!("启动 {} 失败", exe.display()))?;
        if let Err(e) = job.assign(&child) {
            let _ = child.kill().await;
            return Err(e);
        }
        let pid = child.id().unwrap_or_default();
        for out in [
            child
                .stdout
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
            child
                .stderr
                .take()
                .map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Send + Unpin>),
        ]
        .into_iter()
        .flatten()
        {
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    log_line(&line);
                }
            });
        }
        let (kill_tx, kill_rx) = oneshot::channel();
        let (exit_tx, exit_rx) = watch::channel(None);
        tokio::spawn(async move {
            let why = tokio::select! {
                st = child.wait() => match st {
                    Ok(s) => format!("退出码 {}", s.code().map(|c| c.to_string()).unwrap_or("?".into())),
                    Err(e) => format!("等待进程失败：{e}"),
                },
                _ = kill_rx => {
                    let _ = child.kill().await;
                    "已停止".to_string()
                }
            };
            let _ = exit_tx.send(Some(why));
        });
        Ok(Running {
            pid,
            started: Instant::now(),
            config: config.to_string(),
            kill: Some(kill_tx),
            exited: exit_rx,
            _job: job,
        })
    }

    async fn kill(inner: &mut Inner) {
        if let Some(mut r) = inner.running.take() {
            if let Some(k) = r.kill.take() {
                let _ = k.send(());
            }
            let _ =
                tokio::time::timeout(Duration::from_secs(5), r.exited.wait_for(|e| e.is_some()))
                    .await;
            tracing::info!(pid = r.pid, "mihomo 已停止");
        }
    }

    /// Config of the running mihomo, if it runs.
    pub async fn running_config(&self) -> Option<String> {
        let inner = self.inner.lock().await;
        inner
            .running
            .as_ref()
            .filter(|r| r.exited.borrow().is_none())
            .map(|r| r.config.clone())
    }

    /// Records `config` as what the running mihomo uses, after a change was
    /// applied live through its controller (e.g. the mode), so `ensure` does
    /// not restart it. The file is rewritten for the next start.
    pub async fn adopt(&self, config: &str) -> anyhow::Result<()> {
        let mut inner = self.inner.lock().await;
        if let Some(r) = inner.running.as_mut() {
            r.config = config.to_string();
        }
        let file = self.dir.join("config.yaml");
        std::fs::write(&file, config).with_context(|| format!("写入 {} 失败", file.display()))
    }

    /// Stops mihomo (no-op when not running).
    pub async fn stop(&self) {
        let mut inner = self.inner.lock().await;
        Self::kill(&mut inner).await;
        inner.gave_up_on = None;
        inner.restarts.clear();
    }
}

/// mihomo logs `time="…" level=info msg="…"`; keep the level and message.
fn log_line(line: &str) {
    let level = line
        .split("level=")
        .nth(1)
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("info");
    let msg = line
        .split("msg=")
        .nth(1)
        .map(|s| s.trim().trim_matches('"'))
        .unwrap_or(line);
    match level {
        "error" | "fatal" | "panic" => tracing::error!(target: "mihomo", "{msg}"),
        "warning" | "warn" => tracing::warn!(target: "mihomo", "{msg}"),
        "debug" => tracing::debug!(target: "mihomo", "{msg}"),
        _ => tracing::info!(target: "mihomo", "{msg}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_bundled_exe_and_version() {
        let Some(exe) = find_exe() else {
            eprintln!("mihomo.exe not found, skipped");
            return;
        };
        let v = version(&exe).unwrap();
        assert!(v.starts_with("v1."), "{v}");
    }

    #[test]
    fn rejects_bad_config() {
        let Some(exe) = find_exe() else { return };
        let dir = std::env::temp_dir().join(format!("venet-mihomo-bad-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.yaml");
        std::fs::write(&file, "proxies:\n  - {name: x, type: nonsense}\n").unwrap();
        let r = test_config(&exe, &dir, &file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.is_err());
    }

    /// Starts mihomo on a loopback port with no TUN for a moment, then stops it.
    #[tokio::test]
    async fn starts_and_stops() {
        let Some(_) = find_exe() else { return };
        let dir = std::env::temp_dir().join(format!("venet-mihomo-run-{}", std::process::id()));
        let k = Kernel::with_dir(dir.clone());
        let cfg = "mixed-port: 17890\nbind-address: 127.0.0.1\nallow-lan: false\nrules:\n  - MATCH,DIRECT\n";
        k.ensure(cfg).await.map_err(|e| format!("{e:?}")).unwrap();
        tokio::time::sleep(Duration::from_millis(800)).await;
        let st = k.status().await;
        assert!(st.running, "{st:?}");
        k.stop().await;
        assert!(!k.status().await.running);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
