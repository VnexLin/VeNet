# VeNet 交接文档（给接手的 Worker）

> 用途：让新的 Worker 不读历史对话也能接着开发。内容包括已确定的方案、运行结构、代码地图、当前进度、约定和下一步。
> 原始需求见 [PROJECT_PLAN.md](../PROJECT_PLAN.md)，使用说明见 [USAGE.md](USAGE.md)，开发说明见 [DEVELOPMENT.md](DEVELOPMENT.md)，报错码见 [ERRORS.md](ERRORS.md)。本文最初写于 2026-11-28，最近一次更新 2026-11-29（内置内核、订阅编辑、全局扩展、DNS 覆写、便携版打包）。

---

## 1. 项目目标

- **场景**：校园网**按设备限速**，每台设备约 50 Mbps。电脑连校园网 WLAN，手机也连同一 WLAN，并通过 **USB 网络共享**给电脑提供第二条出口。
- **做法**：把**不同连接**分配到不同网卡，总带宽接近两条线之和。
- **限制**：没有中转服务器，只能按连接调度，单个 TCP 连接的速度上限仍是一条线。
- **平台**：只支持 Windows x64。这是个人学习项目，默认只在本机使用。

## 2. 已确认的决策（不要推翻，有疑问先问用户）

| 项目 | 决定 |
|---|---|
| 名称 | VeNet |
| 技术栈 | **全 Rust 内核** + Tauri 2 + Vue 3 + TypeScript 界面。不引入 Go。M4 的 TUN 用 Rust 用户态协议栈（ipstack / netstack-smoltcp）；只有实测不行时才考虑 Go gVisor 辅助进程，且需用户同意安装 Go |
| UI 库 | Naive UI、Pinia、vue-router、@lucide/vue、uPlot（图表）；要求简洁美观，支持浅色、深色和跟随系统 |
| 进程结构 | 内核作为 **Windows 服务** `VeNetCore`（LocalSystem）单独提权。界面 `VeNet.exe` 以普通权限运行，只负责管理；内核根据配置自行执行 |
| 前后端通信 | 127.0.0.1 HTTP + WebSocket，Bearer 令牌 |
| 注册与卸载 | 只有**服务**和**网卡**需要注册，都由用户**在应用内手动**完成；两者都要能安装（注册）、启动（启用）和删除。删除网卡注册会恢复跃点数；删除服务会恢复所有改动 |
| 接管开关 | 侧边栏“接管网络”开关，旁边是**模式选择**。打开开关时如果服务没运行就启动它；打开 VeNet 本身**不会**启动服务。关闭开关时恢复原网络配置，服务继续运行 |
| 内置内核 | **2026-11-29 用户决定**：把 mihomo 预编译程序（Go 构建，但不需要装 Go）作为子进程打包进来，订阅、代理、测速、规则在 VeNet 里完成，不再需要修改外部 Clash。顺序：应用 → mihomo（TUN / 系统代理 → 规则 / 全局 / 直连）→ 走代理的发往节点，直连交给 VeNet 并线。见 `kernel.rs`、`profile.rs`、`subs.rs` |
| 接管模式 | **系统模式（默认）**：VeNet 自己接管，目前用系统代理，以后加自己的 TUN。**Clash Verge**：自动向它注入联动代码。**Clash Mi**：联动，脚本由用户手动应用。Mihomo 只是适配对象，**不是必需的** |
| 系统模式确认 | 开启前弹窗，让用户确认没有其他 TUN 或代理在运行，并列出检测到的冲突（文案已写好） |
| 默认出口 | 有已注册、已启用且在线的网卡时**只用这些**；否则自动使用在线的物理 WLAN / 以太网卡，**不回退到系统默认路由**（它可能是 TUN，会形成环路） |
| 端口 | 混合入口默认 **10823**，只监听 127.0.0.1，设置里只改端口；同一端口支持 HTTP + SOCKS5（含 UDP） |
| UDP | SOCKS5 UDP ASSOCIATE，按五元组固定在一张网卡上 |

## 3. 运行结构

```
┌────────────────────────────── 用户会话 ──────────────────────────────┐
│ VeNet.exe（Tauri，普通权限）                                          │
│  ├ Rust 端命令：查询/启动/停止服务（SCM）、经 UAC 安装/删除服务、       │
│  │              读控制文件、通知 WinINet 刷新代理设置                   │
│  └ WebView（Vue）：HTTP/WS → 127.0.0.1:47821（Bearer 令牌）            │
└──────────────────────────────────────────────────────────────────────┘
                 │ 控制 API                     ▲ 事件流（hello/heartbeat/log/stats）
                 ▼                              │
┌──────────────── venet-core.exe service（SYSTEM，服务 VeNetCore）───────┐
│ 控制 API（axum）  ── AdapterManager（网卡发现/注册/跃点数/重新识别）    │
│                  ── Takeover（接管开关与模式）                          │
│                        ├ 系统模式：HKU\<SID> 系统代理（备份/恢复）      │
│                        ├ Clash Verge：注入 Script.js + 命名管道切策略组 │
│                        └ Clash Mi：控制接口切策略组                     │
│ 混合入口 127.0.0.1:10823（HTTP / SOCKS5 TCP / SOCKS5 UDP）              │
│   → 调度（轮询 + 失败换线）→ 绑定网卡出站（bind + IP_UNICAST_IF）       │
│   → 按网卡解析 DNS（绑定网卡发出）→ 双向中继（实时计数）                │
│ 后台任务：每 3 秒巡检网卡，每 10 秒重新应用接管，每 1 秒推送速率       │
└──────────────────────────────────────────────────────────────────────┘
        │ 绑定 WLAN                          │ 绑定手机 USB 共享（RNDIS）
        ▼                                    ▼
      校园网 WLAN                         手机 → 校园网 WLAN
```

**流量路径：**
- **系统模式**：应用 → Windows 系统代理 → VeNet 混合入口 → 网卡。
- **Clash 模式**：应用 → Clash TUN → Clash 规则 → 原本 DIRECT 的流量进入策略组 `VeNet` → `VeNet-Auto`（fallback 组）→ `VeNet-Core`（SOCKS5 127.0.0.1:10823）→ VeNet → 网卡。
- **防环路**：出站 socket 用 `IP_UNICAST_IF` 强制走物理网卡，绕过任何 TUN 的路由；联动脚本另外加了 `PROCESS-NAME,venet-core.exe,DIRECT`。

**数据目录**：`%ProgramData%\VeNet`。安装时设为受保护 ACL：SYSTEM 和 Administrators 完全控制，安装用户只读。
- `control.json`：控制接口监听地址 + 令牌
- `config.json`：网卡注册、接管开关与模式、端口、Clash 设置、系统代理备份、Clash Verge 注入记录
- `logs\core.*.log`：按天滚动，保留 7 天
- 开发时可用环境变量 `VENET_DATA_DIR` 指向项目内的 `.dev-data`

## 4. 代码地图

```
Cargo.toml                    workspace（venet-common, venet-core, app/src-tauri）
crates/venet-common/          共享：常量、路径、control.json、API 事件类型
  src/errcode.rs              报错码（VN-T/A/S/C…）与 Coded 错误类型；说明见 docs/ERRORS.md
  src/svc.rs                  SCM 查询、启动、停止（安装用户有启停权限）
  src/security.rs             令牌 SID、是否提权、受保护目录 ACL
  src/elevate.rs              UAC（ShellExecuteEx runas）并等待
crates/venet-core/src/
  main.rs                     子命令：service / run / install / uninstall
  install.rs                  安装（ACL、服务、失败自动重启、授权安装用户启停）与卸载
  service.rs                  SCM 入口
  runtime.rs                  启动流程、AppState、后台任务、优雅停机
  api.rs                      控制 API 与 WebSocket
  logging.rs                  日志（控制台 / 滚动文件）+ 环形缓冲 + 广播
  config.rs                   config.json 结构（带默认值和旧字段兼容）
  netif/discover.rs           GetAdaptersAddresses + GetIfEntry2、GetBestInterfaceEx
  netif/classify.rs           网卡分类与筛选（推荐/排除原因、虚拟网卡禁止注册）
  netif/metric.rs             跃点数读写（Get/SetIpInterfaceEntry）
  adapters.rs                 注册/启用/删除、重新识别、跃点数应用与恢复、卸载时全部恢复
  outbound.rs                 出口集合（注册优先，否则自动 WLAN/以太网）、轮询、计数与速率
  dialer.rs                   绑定网卡出站（bind + IP_UNICAST_IF / IPV6_UNICAST_IF）、出网检测
  dns.rs                      最小 A 记录解析器（经所选网卡发往它自己的 DNS）+ TTL 缓存
  proxy/mod.rs                混合入口分流（首字节 0x05 → SOCKS5，否则 HTTP）、连接与换线、绕过规则
  proxy/socks5.rs             SOCKS5 握手、回复、UDP 头编解码
  proxy/http.rs               HTTP 代理（CONNECT 与普通 HTTP 单请求转发）
  proxy/udp.rs                UDP ASSOCIATE 中继（每个目标一个绑定网卡的 socket，空闲 60 秒）
  proxy/relay.rs              双向拷贝 + 实时计数
  conntrack.rs                活跃连接表
  takeover.rs                 接管开关与三种模式、预检、释放
  kernel.rs                   内置内核：查找 mihomo.exe、`-t` 校验配置、无窗口子进程 + 作业对象（随内核退出）、日志转发、崩溃重启保护
  enhance.rs                  订阅增强：规则编辑（前置/后置/停用）→ 全局扩展配置（Merge）→ 全局扩展脚本（boa_engine 运行 JS）
  panel.rs                    代理面板：经命名管道访问 mihomo 控制接口（策略组/选择/测速/规则/连接/模式）
  profile.rs                  订阅 → mihomo 配置：VeNet 接管端口/控制管道/模式/TUN/DNS 覆写，DIRECT → VeNet-Auto（VeNet-Core SOCKS5 + DIRECT 兜底），可选节点 dialer-proxy
  subs.rs                     订阅：下载（UA clash.meta，读 subscription-userinfo）、校验、存 `<data>\mihomo\profiles`、更新/切换/删除、定时更新
  vnic.rs                     VeNet 虚拟网卡：动态加载 wintun.dll，创建/移除网卡（固定 GUID），删除驱动
  sysproxy.rs                 HKU\<SID> 或 HKCU 系统代理读写、逐字节备份恢复、用户目录
  mihomo.rs                   mihomo 控制接口客户端（命名管道 / TCP），切换策略组
  clash_script.rs             联动脚本生成；Clash Verge 全局 Script.js 注入与移除
app/src-tauri/src/lib.rs      Tauri 命令（服务、UAC、控制文件、刷新代理设置）
app/src-tauri/src/startup.rs  托盘、关闭到托盘、`--silent`、当前用户 Run 启动项
app/src/views/SubscriptionsView.vue  订阅页：订阅管理、规则编辑、配置文件编辑、全局扩展、最终配置预览
app/src/components/kernel/    RuleEditor（规则编辑器）、DnsEditor（完整 DNS 覆写）
scripts/release.ps1           一键发布：release 版内核 → bundle-staging → NSIS 安装包 → 便携版（输出 release/，不进 git）
scripts/package.ps1           便携版打包
app/src-tauri/tauri.bundle.json   只用于发布的 Tauri 配置（resources、NSIS perMachine、钩子）
app/src-tauri/installer-hooks.nsh NSIS 钩子：安装前停服务、安装后启动、卸载前还原
app/src/                      Vue：layouts/MainLayout、views/*（概览/网卡/连接/日志/设置）、
                              components/TakeoverSwitch、settings/*、stores/*、composables/*
scripts/dev.ps1, dev.cmd      调试启动脚本
```

## 5. 关键机制细节

### 5.1 网卡筛选（classify.rs）
- **保留**：IfType 71（WLAN）、6（以太网）。**排除**：131（隧道）、53（专有虚拟网卡）等。
- 必须是硬件网卡（`HardwareInterface`）。RNDIS 手机共享是 USB 硬件，会被保留。
- 关键字黑名单只作兜底：mihomo、tailscale、vmware、sangfor、hyper-v、wintun 等。
- 推荐条件：已连接 + 有可用 IPv4（排除 169.254）+ 有默认网关。
- 实测本机：WLAN 被推荐；Mihomo、Tailscale、VMware、Hyper-V、Sangfor、Wi-Fi Direct 都被排除或禁止注册。

### 5.2 跃点数（adapters.rs + metric.rs）
- 注册时可勾选“调高跃点数”（手机 USB 共享默认勾选，目标 500）。同时调整 IPv4 和 IPv6，并按（网卡 GUID，协议族）记录原值。
- 删除注册时恢复原值。网卡不在线时转入 `pending_restores`，等它重新上线再恢复。删除服务时全部恢复。
- 重新识别：手机重插后如果变成新 GUID，按“USB 共享类型 + 去掉 `#n` 后缀的描述”唯一匹配，自动绑定并重新调高跃点数。
- 修改跃点数需要 SYSTEM / 管理员权限；控制台模式不行，会明确报错。

### 5.3 调度与出站
- 每个新连接按轮询选网卡，失败依次换下一张。UDP 按流固定出口。
- **出口健康**（outbound.rs `Health`）：每 15 秒及出口列表变化时，经每张出口网卡做 TCP 探测（`dialer::probe`，223.5.5.5:53 / 119.29.29.29:53）；连接超时、网络/主机不可达或 DNS 失败时 3 秒内重新探测（拒绝连接不算）；连接成功立即恢复。`pick_order` 先轮询可用出口，再接探测失败的出口作为最后兜底。UDP 流所在出口探测失败且有其他可用出口时，在 10 秒清理时关闭该流，下一个数据包换出口重建。`OutboundRate.healthy` 供概览页显示“无法出网”。
- 域名用所选网卡自己的 DNS 解析（失败时回落 223.5.5.5 / 119.29.29.29），查询同样绑定网卡，因此不会拿到 TUN 的 fake-ip（198.18.x）。
- **不参与并线、直接走系统路由的目标**：回环、私有、链路本地地址，以及路由表通过更具体路由送往其他网卡的地址（`routed_elsewhere`，例如 Tailscale 100.64/10、VPN 网段）。这是拿用户真实的 Clash 规则测试时发现并修复的。
- 实测：经 WLAN 单连接约 49 Mbps（单设备限速上限）；绑定网卡后可以绕过 Mihomo TUN 直接出网。

### 5.4 接管（takeover.rs）
- 状态 `effective`：`off` / `clash` / `system_proxy` / `blocked`。`blocked` 时附带 `problem`，用中文说明原因。
- **系统模式**：
  - 服务以 SYSTEM 运行时，通过 `WTSGetActiveConsoleSessionId` 找到当前登录用户，修改 `HKU\<SID>\...\Internet Settings`；控制台模式改 HKCU。
  - 写入前逐字节备份 `ProxyEnable`、`ProxyServer`、`ProxyOverride`、`AutoConfigURL` 和 `Connections\DefaultConnectionSettings`，存进 config.json。
  - 恢复时先确认当前设置仍是 VeNet 写的；如果被其他程序改过，就不覆盖。
  - 界面在状态变化后调用 `InternetSetOption` 让 WinINet 刷新。
  - 预检 `/takeover/preflight` 检查三项：其他程序的系统代理、默认出口是否为虚拟网卡、Clash 是否在运行。
- **Clash Verge**：
  - **只在接管打开时**（选择该模式时界面会先确认）向 `%APPDATA%\io.github.clash-verge-rev.clash-verge-rev\profiles\Script.js` 末尾追加带 `// >>> VeNet BEGIN` / `// <<< VeNet END` 标记的代码块。代码块用 `main = (function(userMain){...})(main)` 包装用户原有的 `main`。
  - 写入前把原文件逐字节存进 config.json 的 `verge_backup`（`original` + `written`，先持久化再写文件），另存一份 `Script.js.venet-backup` 方便用户找到（已存在则不覆盖）。
  - 写入后需要用户在 Clash Verge 中“重新加载配置”一次，因为无法从外部触发它重新生成配置。
  - 控制管道按前缀 `verge-mihomo` 自动查找。实测名称是 `\\.\pipe\verge-mihomo-production-<hash>`，和配置文件里写的不一样，所以必须枚举。访问不需要 secret。
  - 关闭接管、切换模式、服务停止或删除时还原：文件仍等于 `written` 就写回 `original`（原本不存在就删除）；被改过就只去掉代码块，保留用户修改。旧版本留下的 `verge_injected` 只做去块处理。
- **Clash Mi**：本机没有安装，无法确认它的配置格式和管道名。目前猜测管道前缀为 `clashmi` / `clash-mi`，可以在设置里手动填写控制接口；联动脚本需要用户手动应用。
- **联动脚本（clash_script.rs，唯一来源）**：
  - 把规则、子规则、策略组成员里所有 `DIRECT` 改为 `VeNet`；
  - 添加 `VeNet-Core`（socks5 + udp）、`VeNet-Auto`（fallback [VeNet-Core, DIRECT]，健康检查 hicloud generate_204，间隔 10 秒）、`VeNet`（select [DIRECT, VeNet-Auto]），并在最前面插入 `PROCESS-NAME,venet-core.exe,DIRECT`；
  - 重复应用结果不变（已用 Node 验证）。
- **停机**：服务停止或 `POST /shutdown`（仅控制台模式）时，先把 Clash 切回 DIRECT、恢复系统代理，再关闭入口；配置保持不变，下次启动自动恢复。如果内核意外退出，Clash 的 fallback 组会自动回落 DIRECT。

### 5.5 安全
- 控制 API 只监听回环地址，每个请求都需要令牌（WebSocket 用 `?token=`）。CORS 只允许 `tauri.localhost` 和 `localhost:1420`。
- 代理入口只监听 127.0.0.1，无认证。
- 安装时由界面把**自己的 SID** 传给提权进程（`--user-sid`），这样“以其他管理员身份提权”的情况下，授权的仍是正确的用户。

## 6. 控制 API（/api/v1，Bearer 令牌）

失败的请求返回 `{"code": "VN-A…", "error": "…"}`；接管状态里的 `problem` 是 `{code, message}`；Tauri 命令返回 `[VN-S…] …` 字符串。所有报错码定义在 `venet-common/src/errcode.rs`，说明在 [ERRORS.md](ERRORS.md)。**新增报错码时两处都要加**，`every_code_is_documented` 测试会检查。

| 方法 | 路径 | 说明 |
|---|---|---|
| GET | /health | 内核状态 |
| GET | /logs?limit= | 最近日志 |
| GET | /ws?token= | 事件：hello / heartbeat / log / stats（每秒） |
| GET | /adapters | 网卡、注册项、默认出口 |
| POST | /adapters/register | {guid, manage_metric, target_metric?} |
| POST | /adapters/{id}/enable | {enabled} |
| POST | /adapters/{id}/unregister | 删除注册并恢复跃点数 |
| POST | /adapters/probe | {guid} 绑定该网卡做出网检测 |
| GET | /connections | 活跃连接 |
| GET/PUT | /takeover | 状态 / {enabled} |
| GET | /takeover/preflight | 系统模式冲突预检 |
| PUT | /settings/mode | {mode}: system / clash_verge / clash_mi |
| PUT | /settings/port | {port} |
| PUT | /settings/clash | {controller, secret?, group, target} |
| POST | /clash/test | 检查 Clash 连接与策略组 |
| GET | /clash/script?dialer= | 联动脚本文本 |
| POST | /shutdown | 控制台模式正常退出（调试脚本使用） |
| GET | /kernel | 内置内核：运行状态、设置、订阅列表 |
| PUT | /kernel/settings | {mixed_port, allow_lan, mode, tun, dns, bond_direct, bond_nodes}，会按需重启 mihomo |
| POST | /kernel/profiles | {name, url} 下载订阅，或 {name, content} 粘贴导入 |
| POST | /kernel/profiles/{id}/{update\|activate\|delete} | 更新 / 切换 / 删除订阅 |
| GET | /kernel/profiles/{id}/outline | 订阅原始规则、策略组与节点名、已保存的规则编辑 |
| PUT | /kernel/profiles/{id}/rules | {prepend, append, delete}，更新订阅后仍保留 |
| GET / PUT | /kernel/profiles/{id}/content | 订阅配置文件原文（链接订阅下次更新会覆盖） |
| GET / PUT | /kernel/extend | 全局扩展 {merge, script}；保存前用当前订阅试运行 |
| GET | /kernel/preview | mihomo 实际使用的最终配置（密钥打码） |
| GET | /kernel/proxies | 策略组与节点（含最近延迟），按配置顺序 |
| POST | /kernel/proxies/select | {group, name} |
| POST | /kernel/delay | {name} 或 {group}：测延迟 → {名称: 毫秒}，0 为失败 |
| PUT | /kernel/mode | {mode}：rule / global / direct，即时生效并保存 |
| GET | /kernel/rules | 规则列表 |
| GET | /kernel/connections | 内核连接 |
| POST | /kernel/connections/close | {id?}，不带 id 关闭全部 |
| GET | /vnic | 虚拟网卡状态（是否安装、是否存在、接口序号、驱动版本、DLL 路径） |
| POST | /vnic/install | 创建虚拟网卡并记住（每次内核启动时重建） |
| POST | /vnic/uninstall | 移除虚拟网卡；没有其他程序使用时删除 Wintun 驱动 |

## 7. 开发与运行

```powershell
pnpm --dir app install
```

```powershell
.\dev.cmd
```

- `dev.cmd` / `scripts\dev.ps1` 的模式：
  - `-Mode app`（默认）：新窗口运行控制台内核 + Tauri 开发窗口；
  - `-Mode web`：控制台内核 + Vite，并在浏览器打开带 `devToken` 的地址；
  - `-Mode core`：只运行内核；
  - `-Mode service`：连接已安装的服务。
- 退出时脚本会调用 `/shutdown` 让内核正常退出。
- 浏览器调试：`http://localhost:1420/?devToken=<.dev-data/control.json 里的 token>`。这条路径只在 `vite dev` 下存在。调试内核不在 47821 端口时加 `&devPort=<端口>`（例如服务正在运行时，用另一个数据目录和端口跑调试内核）。
- 检查：

```powershell
cargo test; cargo clippy --all-targets; pnpm --dir app build
```

- 服务运行时会锁定 `target\debug\venet-core.exe`，重新编译前先在界面停止服务。

## 8. 当前进度

| 里程碑 | 状态 |
|---|---|
| 骨架（服务、API、界面） | 完成 |
| M0 网卡发现、注册、跃点数 | 完成（原 M0 的 mihomo 配置生成已被 Clash 联动取代） |
| M1 SOCKS5 + 轮询 + 中继 | 完成 |
| 接管开关与模式、HTTP 入口、UDP、系统代理、Clash Verge 注入 | 完成 |
| M2 剩余部分 | 出口健康检查与故障转移已完成（2026-11-29）。未做：NotifyIpInterfaceChange 热插拔（目前是 3 秒轮询）、加权调度、**按目标粘滞**（一致性哈希 + TTL） |
| M3 分段下载器 `bond-get` | 未做 |
| M4a 虚拟网卡安装/删除 | 完成：wintun 0.14.1 已在用户同意后下载到 `third_party/wintun`（哈希与签名已核对）；网卡页“VeNet 虚拟网卡”卡片 |
| M6a 内置内核基础 | 完成：mihomo v1.19.34（用户提供压缩包，哈希与 GitHub 发布一致）放在 `third_party/mihomo`（exe 不进 git）；“内置内核”接管模式（TUN 或系统代理）；订阅链接/粘贴导入/更新/切换/删除/定时更新；规则/全局/直连；混合端口；局域网连接；DNS 覆写；直连并线与节点并线；报错码 T401–T405、A601–A603；设置页“内置内核”卡片 |
| M6b 代理面板 | 完成：“代理”页（策略组与节点、单个/整组测延迟、选择节点、规则列表、内核连接与关闭）；侧边栏与页头的规则/全局/直连即时切换（经控制接口，不重启 mihomo）；节点选择存入 mihomo 的 cache.db，重启后保留；报错码 A611、A612 |
| M6b+ 待机 | 完成：未接管时内置内核待机，代理页可看节点、测速、选择（选择保存在 cache.db，打开接管后生效）；侧边栏模式切换不再溢出；VN-T202 写明当前代理地址并识别 Clash Verge / v2rayN；修复接管被阻止时 mihomo 反复重启；调试页面支持 `devPort` 参数连接其他端口的调试内核 |
| M6d 订阅编辑与 DNS | 完成：订阅页（规则编辑器、配置文件编辑、全局扩展配置 YAML 与脚本 JS、最终配置预览）；DNS 覆写覆盖截图中全部选项（mihomo v1.19.34 均支持，已逐项核对源码字段名）；报错码 A621、A622 |
| M5 打包 | 完成：`scripts/release.ps1` 一键生成 **NSIS 安装包**（`release/VeNet_<版本>_x64-setup.exe`，用户 2026-11-29 同意 Tauri 下载 NSIS 工具）和**便携版**（`scripts/package.ps1`：`release/VeNet-<版本>-portable-x64/` 与 zip）。安装包配置只在 `app/src-tauri/tauri.bundle.json`（release 专用，`tauri dev` 不受影响），钩子在 `installer-hooks.nsh` |
| M6c 启动行为 | 完成：托盘图标（显示 / 退出）；关闭窗口最小化到托盘（可关）；登录后自动打开（当前用户 `Run` 启动项，界面开关）；`--silent` 静默启动；单实例（再次打开时唤出已有窗口）；报错码 S302 |
| M4b VeNet 自己的 TUN | **冻结**（见第 11 节决策 D1）：mihomo 的 TUN 已覆盖全局接管；`vnic.rs` 保留，可安装/删除，但不再扩展 |


**已实测（2026-11-29，订阅编辑与 DNS）**：
- 真实 mihomo `-t` 接受：完整 DNS 覆写（全部字段）+ 规则编辑 + 扩展配置 + 扩展脚本后的配置；
- 界面（调试内核 + 独立数据目录 + 端口 47822，不影响用户正在运行的服务）：规则编辑器添加前置规则、停用订阅规则并保存；扩展脚本语法错误被拒绝（A621 带 boa 的报错位置），正确脚本保存后预览里规则顺序正确、DIRECT 已改为 VeNet-Auto、密钥打码；DNS 编辑器“遵循路由规则”缺少代理节点 DNS 时拒绝保存，保存后 mihomo 以新配置重启且包含域名服务器策略与 Hosts；
- 便携版：release 版 venet-core / mihomo 可运行，zip 内文件与 SHA256SUMS 一致。

**已实测（2026-11-29 补充）**：
- 真实 mihomo v1.19.34：`-t` 接受生成的配置（含 TUN、DNS 覆写、节点 dialer-proxy）；在作业对象中启动与停止；控制管道上的策略组读取、选择节点、规则、连接、关闭连接、模式即时切换（`panel::tests::live_panel_roundtrip`，自用测试管道和端口）；
- 管理员权限判断修复后，用户在服务模式下成功创建 VeNet 虚拟网卡（Wintun 0.14，GUID 正确）；
- 界面（调试内核 + 独立的临时数据目录，未开启接管）：设置页“内置内核”卡片显示 mihomo 版本、粘贴导入订阅、切换到内置内核模式后侧边栏出现规则/全局/直连并能保存；“代理”页在内核未运行时显示空状态。

**已实测**（本机，控制台模式，只有 WLAN）：网卡筛选；绑定网卡出站；SOCKS5、HTTP、UDP 转发；按网卡解析 DNS；Tailscale 绕过；约 49 Mbps 吞吐；Clash 管道连接；系统模式与 Clash Verge 的确认弹窗（都取消，没有改动系统）；脚本在用户真实 Script.js 的**副本**上运行正确；调试脚本可以正常停止内核。

**未实测（需要用户同意或真实环境）**：
- 服务安装与删除（UAC）；
- 虚拟网卡的实际创建与删除（需要服务，会安装 Wintun 驱动）；
- 服务模式下实际修改跃点数与恢复；
- 系统模式实际写入并恢复系统代理；
- 实际注入 Clash Verge 并重新加载后的联动；
- 插上手机后两条线叠加；
- Clash Mi 全部功能；
- **内置内核实际接管**（需要打开接管：系统代理或 TUN 会改动系统）：真实订阅下载、节点连通与测速、TUN 模式、局域网连接、DNS 覆写效果、直连并线与节点并线的实际吞吐；
- 托盘、静默启动、开机自启（需要在 Tauri 窗口中操作，会写当前用户的 `Run` 启动项）。

## 9. 工作约定（用户明确要求）

1. **修改全局环境前必须征得用户同意**：全局安装、环境变量、PATH、注册表、服务、网卡设置、系统代理、其他软件（Clash Verge）的配置都算。未经同意只能在项目目录内建临时环境（pnpm store 已放在项目内的 `.pnpm-store`）。临时脚本放会话的 scratchpad，不要放 `/tmp`。
2. 修改系统设置的代码必须**有确认提示和恢复逻辑**。
3. 不要硬编码网卡名称和 IP。
4. 每完成一个里程碑：说明怎么运行、怎么验证，并给出下一步建议。用户关注**完成度和精确性**。
5. 提交信息用中文，结尾加 `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`。只在用户要求时提交，不要擅自推送。
6. 界面上没有的数据显示“—”或空状态，**不要伪造数据**。
7. 浏览器的 `QUIC/UDP 443` 会通过 UDP 转发；单连接速度上限是一条线，这一点要在界面文案中说清楚。

## 10. 建议的下一步

1. 请用户在真实环境验收第 8 节中“未实测”的各项：先在设置里“重新安装”服务（管理员权限判断已修复），再添加订阅、切到内置内核打开接管，最后插手机看两条线叠加。
2. **M2**：
   - 按目标粘滞：同一域名或 IP 在 TTL 内固定走一条线，避免登录态、风控、校园网认证出问题；
   - 加权调度：按实时吞吐和活跃连接数；
   - 用 `NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange` 替代轮询；
3. **内置内核增强**（按价值排序）：实时流量与内存（mihomo `/traffic`、`/memory` 是流式接口，需在内核侧转成 WebSocket 事件）；规则集 / GeoIP 数据手动更新按钮；订阅的单独更新间隔设置（字段 `update_hours` 已有，界面未开放）；代理页节点筛选与按延迟排序。
4. **安装包实机验收**：在干净的系统上安装 → 装服务 → 升级安装（服务应自动停止再启动）→ 卸载（应删除服务并还原系统代理、跃点数、Clash Verge 脚本、虚拟网卡）。代码签名未做（安装时 SmartScreen 会提示未知发布者）。
4a. 订阅页可加：订阅单独的更新间隔（字段已有）、链接订阅经代理更新、规则集（rule-providers）查看与更新。
5. **M3** 分段下载器。
6. M4b（VeNet 自己的 TUN）只在 mihomo 的 TUN 无法满足时再恢复。
5. **M5** 打包：把 venet-core 作为 sidecar，用 NSIS 安装，处理安装目录和服务路径。

## 11. 决策记录（2026-11-29，用户授权“按推荐自行决定”）

用户要求：后续分支由 Worker 按推荐方案自行决定、做到完成，并在交接时说明每个选择。以下是本轮的选择和理由，后来者如需推翻请先和用户确认。

| 编号 | 问题 | 选择 | 理由 |
|---|---|---|---|
| D1 | 有了内置 mihomo，还要不要继续做 VeNet 自己的 TUN（M4b）？ | 冻结，不删除 | mihomo 的 TUN 成熟、已能全局接管；自研 TUN（用户态协议栈 + 路由 + DNS）工作量大且重复。`vnic.rs` 已能用、隔离良好，保留以备将来 |
| D2 | Clash Verge / Clash Mi 联动模式保留吗？ | 保留 | 已实现并经过备份/还原加固；给继续使用原有 Clash 客户端的人留路；删除没有收益 |
| D3 | 系统模式（不用 mihomo）保留吗？ | 保留，仍为默认 | 没有订阅时最轻量；首次使用不需要任何外部文件 |
| D4 | mihomo 是“编译进去”还是子进程？ | 子进程（预编译 exe） | 不需要装 Go；崩溃不影响 VeNet 内核；许可为 **GPL-3.0**（早先误记为 MIT），以独立进程分发未修改的官方构建，需附带许可证并指明对应源码 |
| D5 | mihomo.exe（61 MB）进不进 git？ | 不进，README 记录来源和哈希 | 体积太大；可从 GitHub 发布页按哈希恢复。wintun.dll（420 KB）可以进 |
| D6 | mihomo 控制接口用 TCP 端口还是命名管道？ | 命名管道 `\\.\pipe\venet-mihomo` + 随机 secret | 不占端口、不暴露到网络；界面只经 VeNet 内核访问 |
| D7 | 规则/全局/直连的切换方式 | 经控制接口 `PATCH /configs` 即时生效，同时保存；`Kernel::adopt` 记录新配置避免重启 | 切换模式不应断开现有连接；设置页表单不再包含模式，避免保存时重启 mihomo |
| D8 | 代理面板放在哪里 | 新增“代理”页（代理 / 规则 / 内核连接三个标签）；原“连接”页保留为 VeNet 并线连接 | 两类连接含义不同：mihomo 的连接看规则和节点，VeNet 的连接看走哪张网卡 |
| D9 | 测速地址 | `https://www.gstatic.com/generate_204`，超时 5 秒 | 业界常用、走代理时可达；国内直连可能不通，因此 VeNet-Auto 的健康检查仍用 hicloud 地址 |
| D10 | 订阅下载走哪条路 | 直接下载（系统路由），UA `clash.meta` | 让机场返回 Clash 格式；若需要代理才能访问，可先粘贴导入，开启后再更新 |
| D11 | 订阅格式 | 只接受 Clash / mihomo YAML，拒绝 base64 节点列表并给出明确报错（A602） | 解析各种分享链接格式工作量大、容易出错；主流机场都提供 Clash 链接 |
| D12 | 开机自启的实现 | 自己写当前用户 `Run` 启动项（Tauri 命令），不引入 autostart 插件 | 依赖少、行为透明；只有界面开关会写入，关掉即删除 |
| D13 | 静默启动与关闭行为 | `--silent` 时窗口不显示只出托盘；关闭窗口默认最小化到托盘（可关）；单实例插件唤出已有窗口 | 代理类软件的通行做法；避免自启后再手动打开出现两个实例 |
| D14 | 节点连接经 VeNet 并线（dialer-proxy）的默认值 | 默认关闭 | VeNet 入口出问题时节点会不可用；UDP 类节点依赖 VeNet 的 UDP 转发，先让用户按需开启 |
| D16 | 未接管时也要能看节点、测速、选择（用户 2026-11-29 提出） | 接管模式为「内置内核」且有订阅时，mihomo 始终运行；接管关闭时为**待机**：不开 TUN、只监听 127.0.0.1（局域网强制关闭）、不改系统代理，VeNet 本机入口同时运行 | 测速和选择必须有正在运行的 mihomo；待机配置与系统代理方式的接管配置相同，打开接管时不必重启；其他接管模式下代理页提供“一键切到内置内核”，不自动后台运行 mihomo（省资源、不意外占端口） |
| D17 | mihomo 控制管道名 | `\\.\pipe\venet-mihomo-<数据目录哈希>` | 调试内核与已安装的服务可以同时运行而不抢管道 |
| D18 | 接管被阻止（例如系统代理被其他程序改掉）时 mihomo 怎么办 | mihomo 只要启动成功就保持运行 | 之前每 10 秒启动再停止一次（实测在用户机器上发生）；保持运行时代理页仍可用 |
| D19 | 全局扩展脚本用什么执行 | boa_engine（纯 Rust JS 引擎，Clash Verge Rev 也用它） | 不需要 Node 等外部运行时；没有文件和网络 API；限制循环 1000 万次、递归 2000 层，死循环会报错而不是卡死 |
| D20 | 增强顺序 | 订阅 → 规则编辑 → 扩展配置 → 扩展脚本 → VeNet 设置 → DIRECT 改为 VeNet-Auto | 与 Clash Verge 一致；VeNet 的端口、TUN、DNS 覆写必须最后生效；用户加的 DIRECT 规则同样并线 |
| D21 | 规则编辑存哪里 | 每个订阅的 `rules`（config.json），不改订阅文件 | 更新订阅后编辑仍有效；“编辑配置文件”另行提供，并提示链接订阅会被下次更新覆盖 |
| D22 | DNS 覆写的列表字段 | 界面用逗号或换行分隔；策略与 Hosts 每行 `域名=值1;值2` | 与 Clash Verge 的写法一致；保存前校验格式与“遵循路由规则需要代理节点 DNS” |
| D23 | 产品构建输出 | 便携版 zip（`scripts/package.ps1`），不做 NSIS | NSIS 需下载全局工具，按约定要先征得同意；便携版不依赖任何额外工具 |
| D24 | 安装包的安装方式与钩子 | NSIS `perMachine`（Program Files，安装时 UAC 一次）；安装前 `sc stop VeNetCore`、安装后 `sc start VeNetCore`；卸载前运行 `venet-core.exe uninstall` 并删除 `Run` 启动项（更新模式下跳过），保留 `%ProgramData%\VeNet` | SYSTEM 服务加载的文件必须普通用户不可改；升级时被锁定的文件需要先停服务；卸载要还原 VeNet 做过的所有系统改动 |
| D25 | 安装包里的二进制从哪来 | 先复制到 `target/bundle-staging/`，`tauri.bundle.json` 的 resources 只引用这里；该配置只在 `tauri build --config` 时合并 | 写在 `tauri.conf.json` 会让 `tauri dev` 也去复制 release 文件，覆盖或锁住 `target/debug` 里的内核 |
| D15 | 调试时验证界面 | 用独立的临时数据目录运行调试内核，不打开接管 | 打开接管会改系统代理；`.dev-data` 里还记录着旧版对用户真实 Clash Verge 脚本的注入，启动它会改动该脚本 |

## 12. 踩过的坑

- **vue-tsc**：模板里静态属性值含 `//`（例如 `placeholder="https://..."`）会让后续表达式被误判为 Ref 而报 “Property 'value' does not exist”。把这类文本放进脚本常量，用 `:placeholder="CONST"` 绑定。
- **Windows PowerShell 5.1**：不带 BOM 的 UTF-8 脚本按 ANSI 读取，中文字符串会让解析失败。`scripts/*.ps1` 必须带 BOM。`Compress-Archive` 不能正确保存中文文件名，打包文件一律用英文名。
- **在 Python 脚本里写 Windows 路径**：`"\v"`、`"\a"` 等会变成控制字符（垂直制表符、响铃），写进源码后很难发现。编辑含反斜杠的 Rust 原始字符串时，按行号替换或用 `chr(92)` 拼接。
- **服务运行时**锁定 `target\debug\venet-core.exe`：要验证新代码，用 `CARGO_TARGET_DIR=target/verify` 另外编译，并用独立数据目录 + 其他端口运行调试内核（界面用 `?devToken=…&devPort=…` 连接）。

