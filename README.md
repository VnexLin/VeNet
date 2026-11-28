# VeNet

网络并线工具：把不同连接分配到多张网卡（如校园网 WLAN + 手机 USB 共享），叠加带宽。完整方案见 [PROJECT_PLAN.md](PROJECT_PLAN.md)。

## 结构

```
crates/venet-common   共享库：常量、数据目录、控制文件、API 类型、Win32 辅助（SCM / ACL / UAC）
crates/venet-core     内核 venet-core.exe：Windows 服务 + 本地控制 API（HTTP / WebSocket）
app/                  图形界面：Tauri 2 + Vue 3 + TypeScript + Naive UI
  src-tauri/          界面的 Rust 部分 VeNet.exe（服务状态、启停、通过 UAC 安装/卸载）
  src/                前端页面
```

进程关系：

```
VeNet.exe（普通权限）
  ├─ 查询 / 启动 / 停止服务        → SCM（安装时已授权当前用户）
  ├─ 安装 / 卸载服务               → UAC → venet-core.exe install / uninstall
  └─ 管理请求                      → http://127.0.0.1:47821/api/v1/*（Bearer 令牌）
                                     ws://127.0.0.1:47821/api/v1/ws?token=…
venet-core.exe service（SYSTEM，服务名 VeNetCore）
```

数据目录：`%ProgramData%\VeNet`（`control.json` 存监听地址与令牌，`logs\` 存日志）。安装时会把该目录设为只有 SYSTEM、Administrators 和安装用户可读。开发时可以用环境变量 `VENET_DATA_DIR` 改到项目内。

## 环境要求

Rust（stable, MSVC）、VS Build Tools（C++）、WebView2、Node.js、pnpm。pnpm 的包存储和缓存都放在项目内的 `.pnpm-store`、`.pnpm-cache`（见 `app/pnpm-workspace.yaml`）。

## 开发

```powershell
pnpm --dir app install
cargo build -p venet-core
```

**方式 A：不安装服务（推荐日常开发）**，内核在控制台运行，数据放在项目内：

```powershell
$env:VENET_DATA_DIR = "$PWD\.dev-data"; .\target\debug\venet-core.exe run
```

```powershell
$env:VENET_DATA_DIR = "$PWD\.dev-data"; pnpm --dir app tauri dev
```

**方式 B：安装服务**，运行 `pnpm --dir app tauri dev`，在“设置 → 内核服务”里点“安装服务”（会弹 UAC）。注意：服务运行时会占用 `target\debug\venet-core.exe`，重新编译内核前要先在界面里停止服务。

卸载：在“设置 → 内核服务 → 卸载服务”操作，可选择同时删除数据目录。

## 内核命令行

| 命令 | 权限 | 说明 |
|---|---|---|
| `venet-core run [--data-dir DIR]` | 普通（修改网卡需管理员） | 前台运行，Ctrl+C 停止 |
| `venet-core install [--user-sid SID] [--auto-start] [--no-start]` | 管理员 | 注册/更新服务，授权该用户读取令牌、启停服务 |
| `venet-core uninstall [--purge]` | 管理员 | 停止并删除服务，`--purge` 同时删除数据目录 |
| `venet-core service` | — | 只由服务管理器调用 |

日志级别用环境变量 `VENET_LOG` 调整（如 `debug`）。

## 检查

```powershell
cargo test; cargo clippy --all-targets; pnpm --dir app build
```
