# VeNet

网络并线工具：把不同连接分配到多张网卡（如校园网 WLAN + 手机 USB 共享），叠加带宽。完整方案见 [PROJECT_PLAN.md](PROJECT_PLAN.md)。

**使用说明见 [docs/USAGE.md](docs/USAGE.md)。**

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

**一键调试**（推荐）：在项目根目录运行，或直接双击 `dev.cmd`：

```powershell
.\dev.cmd
```

| 参数 | 作用 |
|---|---|
| （无）/ `-Mode app` | 编译内核 → 新窗口运行控制台内核（数据在 `.dev-data`，调试日志）→ 启动 Tauri 开发窗口；关闭后自动让内核正常退出 |
| `-Mode web` | 同上，但只启动 Vite，并在浏览器打开已带令牌的页面（`-NoOpen` 不自动打开） |
| `-Mode core` | 只在当前窗口运行内核 |
| `-Mode service` | 不起控制台内核，Tauri 开发窗口连接已安装的服务 |
| `-Log trace` | 内核日志级别（默认 debug） |
| `-NoBuild` | 跳过 `cargo build` |

脚本只设置子进程的环境变量，不改任何全局设置。如果服务正在运行或控制端口被占用，脚本会提示原因后退出。

**发布**：运行 `scripts\release.ps1`，生成 NSIS 安装包（`release\VeNet_<版本>_x64-setup.exe`，安装到 Program Files）和便携版 zip，输出在 `release\`（不进 git）。只要便携版时加 `-NoInstaller`（不需要 NSIS）。安装包卸载时会先删除服务并还原 VeNet 做过的系统改动。

接手开发请先读 [docs/HANDOFF.md](docs/HANDOFF.md)（方案、运行结构、代码地图、进度和约定）。界面报错开头的 `[VN-…]` 报错码见 [docs/ERRORS.md](docs/ERRORS.md)。

**手动方式：**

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

## 接管网络

侧边栏的“接管网络”开关旁边可以选择接管模式（设置页同样可改）。打开开关时，如果服务已安装但没运行，会先启动服务；打开 VeNet 本身不会启动服务。开关和模式保存在内核配置里，服务重启后按配置自动恢复。关闭时恢复原来的网络配置，服务继续运行。

| 模式 | 做法 |
|---|---|
| 系统模式（默认） | VeNet 自己接管：把当前登录用户的 Windows 系统代理指向 `127.0.0.1:端口`。改之前逐字节备份原设置（存进 config.json），关闭或换模式时原样写回；如果期间被其他程序改过，就不覆盖。开启前会弹窗确认，并列出检测到的冲突：其他程序设置的系统代理、默认出口是虚拟网卡（TUN/VPN）、Clash 正在运行。需要 TUN 全局接管时用「内置内核」模式。 |
| Clash Verge | Clash Verge 的 TUN 在上游，先按它的规则分流，原本 DIRECT 的流量交给 VeNet。选择该模式时（需确认），内核把联动代码追加到 Clash Verge Rev 的全局扩展脚本 `profiles\Script.js` 末尾（带标记，包装原有 `main`，首次写入前备份为 `Script.js.venet-backup`）；写入后在 Clash Verge 中重新加载配置一次。内核通过 Clash Verge 的控制管道把 `VeNet` 策略组切到 `VeNet-Auto`，关闭或服务停止时切回 DIRECT。换模式或删除服务时自动移除联动代码。 |
| 内置内核 | VeNet 运行打包的 mihomo（`third_party/mihomo`，见其 README）：在“设置 → 内置内核”添加订阅（Clash / mihomo 格式链接或粘贴配置），选择系统代理或 TUN 接管；mihomo 按规则 / 全局 / 直连分流，走代理的发往节点，直连流量交给 VeNet 按连接并线。“代理”页可选节点、测延迟、看规则和连接；侧边栏可即时切换规则 / 全局 / 直连。“订阅”页可编辑每个订阅的规则、编辑配置文件，并设置全局扩展配置（YAML，与 Clash Verge 的 Merge 相同）和全局扩展脚本（JS）。还支持局域网连接、完整的 DNS 覆写、节点连接也经 VeNet 并线；未打开接管时内核待机，仍可选节点和测速。 |
| Clash Mi | 与 Clash Verge 相同的联动方式；联动脚本需在设置 → Clash 联动中复制，手动加到 Clash Mi 的覆写 / 扩展脚本。找不到 Clash Mi 时在“高级”中填写它的控制接口（`127.0.0.1:端口` + secret）。 |

联动脚本把规则、子规则和策略组里所有 DIRECT 改为 `VeNet`，并添加 `VeNet-Core`（SOCKS5，含 UDP）、`VeNet-Auto`（fallback：VeNet 未运行时自动回落 DIRECT）、`VeNet` 以及 `PROCESS-NAME,venet-core.exe,DIRECT`；可重复应用。

代理入口：`127.0.0.1:<端口>`（默认 **10823**，设置里只改端口），同一端口支持 SOCKS5（CONNECT + UDP ASSOCIATE）和 HTTP 代理（CONNECT + 普通 HTTP）。

出口选择：

- 有已注册且启用、在线的网卡时只用它们；否则自动使用所有在线的物理无线/以太网卡，不会回到系统默认路由（它可能是代理 TUN，会形成环路）。
- 每个新连接按轮询分配，连接失败自动换下一张网卡；UDP 按“客户端 + 目标”固定在一张网卡上，空闲 60 秒结束。
- 域名用所选网卡自己的 DNS 解析（失败时回落 223.5.5.5 / 119.29.29.29），查询同样绑定网卡，不会拿到代理 TUN 的 fake-ip。
- 不参与并线、直接走系统路由的目标：本机、局域网、链路本地地址，以及路由表经更具体路由送往其他网卡的地址（如 Tailscale 的 100.64.0.0/10、VPN 网段）。

网卡在“设置 → 网卡”或网卡页管理：添加（注册）、启用/停用、删除（恢复跃点数）。删除服务时会先关闭接管、恢复系统代理、移除 Clash Verge 联动代码，删除所有网卡注册并恢复跃点数。

验证叠加：注册两张网卡后，用多线程下载器（如 aria2c `-x 8 --all-proxy=http://127.0.0.1:10823`）下载大文件，连接页里两个出口都应有连接，概览页总速率接近两条线之和。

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
| POST | `/adapters/{id}/enable` | `{enabled}`：启用 / 停用注册的网卡 |
| GET | `/connections` | 活跃连接 |
| GET / PUT | `/takeover` | 接管状态 / `{enabled}` |
| PUT | `/settings/mode` | `{mode}`：`system` / `clash_verge` / `clash_mi` / `builtin` |
| PUT | `/settings/port` | `{port}`：代理入口端口 |
| PUT | `/settings/clash` | `{controller, secret?, group, target}` |
| POST | `/clash/test` | 检查 Clash 控制接口与策略组 |
| POST | `/shutdown` | 控制台模式正常退出（调试脚本使用） |
| GET | `/kernel` | 内置内核：状态、设置、订阅 |
| PUT | `/kernel/settings` | 端口、局域网、TUN、DNS 覆写、并线选项 |
| POST | `/kernel/profiles` | 添加订阅 `{name, url}` 或 `{name, content}` |
| POST | `/kernel/profiles/{id}/{update\|activate\|delete}` | 更新 / 切换 / 删除订阅 |
| GET | `/kernel/profiles/{id}/outline` | 订阅的原始规则、策略组、节点与规则编辑 |
| PUT | `/kernel/profiles/{id}/rules` | `{prepend, append, delete}` |
| GET / PUT | `/kernel/profiles/{id}/content` | 订阅配置文件原文 |
| GET / PUT | `/kernel/extend` | 全局扩展 `{merge, script}` |
| GET | `/kernel/preview` | 最终配置（密钥打码） |
| GET | `/kernel/proxies` | 策略组与节点 |
| POST | `/kernel/proxies/select` | `{group, name}` |
| POST | `/kernel/delay` | `{name}` 或 `{group}` 测延迟 |
| PUT | `/kernel/mode` | `{mode}` 规则 / 全局 / 直连，即时生效 |
| GET | `/kernel/rules` | 规则 |
| GET | `/kernel/connections` | 内核连接；`POST /kernel/connections/close {id?}` 关闭 |
| GET | `/vnic` | VeNet 虚拟网卡状态 |
| POST | `/vnic/install` | 安装（创建）VeNet 虚拟网卡 |
| POST | `/vnic/uninstall` | 删除虚拟网卡，没有其他程序使用时一并删除 Wintun 驱动 |
| GET | `/clash/script?dialer=` | 联动脚本（文本） |
| GET | `/takeover/preflight` | 系统模式开启前的冲突检测 |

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
