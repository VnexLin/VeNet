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

卸载：在“设置 → 内核服务 → 卸载服务”操作，可选择同时删除数据目录。卸载服务时会先取消注册所有网卡，并恢复 VeNet 改过的跃点数。

**只调界面时**（浏览器预览，不启动 Tauri）：在内核以控制台模式运行时打开 `http://localhost:1420/?devToken=<.dev-data/control.json 里的 token>`，页面会直接连接本机内核。这条路径只在 `vite dev` 下存在，生产构建会去掉。

## 网卡注册

- 内核会列出所有网卡，按接口类型、硬件标志、连接状态、IPv4 地址和默认网关判断是否推荐。名称黑名单（Mihomo、Tailscale、VMware、Sangfor 等）只作兜底。虚拟网卡不能注册，以免绑定到 TUN 造成环路。
- 注册和取消注册都要在界面手动确认。注册手机 USB 共享时可勾选“调高跃点数”（默认 500），让系统默认路由继续走 WLAN。VeNet 会记下原值，取消注册或卸载服务时恢复。修改跃点数需要服务（SYSTEM）权限。
- 手机重新插拔后如果出现为新接口（如 Ethernet → Ethernet 2），内核每 3 秒巡检一次，会按描述重新识别，并按需要重新调高跃点数。
- “出网检测”会把 socket 绑定到该网卡（`IP_UNICAST_IF`），向 223.5.5.5:53 / 119.29.29.29:53 发起 TCP 握手，不依赖 Windows 的“无法访问 internet”判断，也不受代理 TUN 影响。
- “生成 Mihomo 配置”（M0 原型）：按已注册网卡生成 `direct` 出站、每张网卡各复制一份代理节点，以及 `consistent-hashing` 负载均衡组和规则。生成结果只在界面中显示，不写入任何文件。

## SOCKS5 并线入口（M1）

- 在“设置 → SOCKS5 代理入口”打开开关（默认 `127.0.0.1:10810`，只允许回环地址，无认证）。
- 每个新连接按轮询分配到一张在线的已注册网卡，出站绑定网卡（`IP_UNICAST_IF`），连接失败会自动换下一张网卡重试；没有可用网卡时走系统默认路由。
- 域名用所选网卡自己的 DNS 解析（失败时回落 223.5.5.5 / 119.29.29.29），查询同样绑定网卡，不会拿到代理 TUN 的 fake-ip。客户端请使用“由代理解析域名”（`socks5h`）。
- 本机、局域网和链路本地地址不参与并线，直接走系统路由。
- 每个连接的出口会写进日志；概览页显示每条线路的实时速率曲线，连接页列出活跃连接。
- 暂不支持 UDP（UDP ASSOCIATE 会返回“命令不支持”），浏览器的 QUIC 会自动回落到 TCP。

验证叠加：注册两张网卡后，用多线程下载器（如 aria2c `-x 8 --all-proxy=socks5://127.0.0.1:10810`）下载大文件，连接页里两个出口都应有连接，概览页总速率接近两条线之和。

## 控制接口

全部在 `/api/v1` 下，需要 `Authorization: Bearer <token>`（WebSocket 用 `?token=`）：

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | `/health` | 内核状态 |
| GET | `/logs?limit=N` | 最近日志 |
| GET | `/ws` | 事件流（hello / heartbeat / log） |
| GET | `/adapters` | 网卡列表、注册项、系统默认出口 |
| POST | `/adapters/register` | `{guid, manage_metric, target_metric?}` |
| POST | `/adapters/{id}/unregister` | 取消注册并恢复跃点数 |
| POST | `/adapters/probe` | `{guid}`：绑定该网卡做出网检测 |
| GET | `/connections` | 活跃连接 |
| GET / PUT | `/proxy` | SOCKS5 入口状态 / `{enabled, listen}` |

WebSocket 事件：`hello`、`heartbeat`、`log`、`stats`（每秒一次，含每个出口的上下行速率）。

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
