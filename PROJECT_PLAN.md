# 网络并线软件（Network Bonding）项目方案

> 本文件是从对话中整理出的项目交接文档。请先完整阅读，再开始工作。
> 第一步：向我确认技术栈（见第 6 节）和当前要做的里程碑，然后再写代码。

## 1. 背景与目标

- 场景：校园网**按设备限速**，每台设备约 50 Mbps，多台设备互不影响。
- 思路：电脑连校园网 WiFi，手机也连同一个 WiFi，再通过 **USB 网络共享**把手机的网络给电脑。电脑同时拥有两条各 50M 的出口，用软件把**不同连接**分配到不同网卡，总带宽叠加到接近 100M。
- 已确认可行：USB 共享网卡能拿到 IP，绑定该网卡可以正常访问外网。两路同时测速**尚未完成**（见第 8 节）。
- 核心限制：没有中转服务器，所以只能**按连接调度**，不能把单个 TCP 连接拆到两条线上。单个连接的速度上限仍是单条线路。

## 2. 开发环境（实测）

- 系统：Windows（x64），PowerShell 可用，自带 curl.exe
- 网卡（`Get-NetAdapter` 实测）：
  | Name | InterfaceDescription | 说明 |
  |---|---|---|
  | WLAN | Intel Wi-Fi 6E AX210 160MHz | 校园网主线路 |
  | Ethernet | Remote NDIS based Internet Sharing Device #2 | 手机 USB 共享（插拔后名字可能变成 Ethernet 2 等） |
  | Mihomo | Meta Tunnel | Clash Verge（mihomo 内核）的 TUN |
  | Tailscale | Tailscale Tunnel | 虚拟网卡 |
  | 以太网 2 | Sangfor SSL VPN CS Support System VNIC | 虚拟网卡 |
  | VMware Network Adapter VMnet1/VMnet8 | VMware | 虚拟网卡 |
  | vEthernet (Default Switch) | Hyper-V | 虚拟网卡 |
  | 以太网 | Realtek PCIe GbE | 物理网口，未插线 |
  | 蓝牙网络连接 | Bluetooth PAN | 未连接 |
- USB 共享网卡实测拿到过 `10.46.118.98`（DHCP 动态分配，不要写死）。
- 手机：realme RMX2173（Android），每次插线后需要手动打开 USB 网络共享。
- 用户平时开着 Clash Verge 的 TUN 模式，也在用 Tailscale。

## 3. 已发现的问题与结论

1. **IPv6 绑定失败**：`curl --interface <IPv4>` 访问同时有 AAAA 记录的域名时报 `Failed binding local connection end`。出站时必须按目标地址的协议族，选该网卡上同协议族的本地地址。
2. **插上 USB 后整机断网**：Windows 给 RNDIS 网卡更低的跃点数，系统默认路由和 DNS 都切到了 USB。修复方法是调高 USB 网卡的 InterfaceMetric（如 500），让 WLAN 保持默认。软件需要自动处理这一点（需要管理员权限，改之前要提示用户）。
3. **"无法访问 internet"是误报**：Windows 联网检测（NCSI）显示无法访问，但绑定这张网卡实测可以出网。判断可用性要靠自己探测，不能依赖 NCSI。
4. **和 Mihomo TUN 的关系**：并线层必须放在分流之后（TUN 入口 → 规则分流 → 并线调度 → 绑定网卡出站）。如果放在 Mihomo 下游，只能看到代理节点的 IP，按目标粘滞会失效。
5. **多路复用协议无法并线**：mux（smux/h2mux）、Hysteria2、TUIC 都在单个连接里跑所有流量，只能走一条线。

## 4. 架构

```
应用程序
  │ IP 包（查路由表）
  ▼
入口层：SOCKS5/HTTP 代理（阶段 1） / 自建 TUN + 用户态协议栈（阶段 2）
  ▼
调度层：按连接（TCP 连接 / UDP 五元组）选择出口网卡
  ▼
出口层：每张注册网卡一个 Dialer，bind 本地 IP + IP_UNICAST_IF/IPV6_UNICAST_IF
  ├─ WLAN
  └─ Ethernet（手机 USB）
中继：两个连接之间双向拷贝，维护连接映射表
```

关键原则：
- 出站 socket **必须强制绑定物理网卡**（`IP_UNICAST_IF` 按网卡索引），跳过路由表，防止流量绕回任何 TUN 形成环路。
- 开启自建 TUN 后，要把自己的 TUN 网卡排除在可用出口之外。
- 和 Mihomo 共存时，Mihomo 规则里加 `PROCESS-NAME,<本程序>.exe,DIRECT` 作为防环路的保险。

## 5. 模块说明

### 5.1 网卡发现与筛选
- 使用 `GetAdaptersAddresses`，按属性判断，**不要只靠名称黑名单**：
  - IfType：71（802.11）、6（以太网）保留；131（隧道）、53（专有虚拟网卡）排除
  - `HardwareInterface` 为真（RNDIS 是 USB 硬件，会被保留；VMware/Hyper-V/TUN 排除）
  - 状态 Up、有 IPv4 地址、有默认网关
  - 最终验证：绑定该网卡探测外网（如 TCP 连接 223.5.5.5:53 或 HTTP 204 探测）
- 名称黑名单（Mihomo、Sangfor、VMware、Tailscale、Hyper-V 等）只作为兜底。
- 界面或配置允许用户手动勾选、排除网卡（"注册网卡"）。

### 5.2 热插拔与健康检查
- 用 `NotifyIpInterfaceChange` / `NotifyUnicastIpAddressChange` 监听网卡和地址变化。
- USB 断开、手机锁屏、IP 变化时自动下线该出口，新连接改走其他线路。
- 网卡名或索引变化时（Ethernet → Ethernet 2）自动重新识别。
- 定期探测每条线路：握手延迟、成功率、小流量测速，结果作为调度权重。

### 5.3 跃点数管理
- 注册 USB 网卡时，自动把它的 InterfaceMetric 调高（默认 500），保证系统默认路由仍走 WLAN。
- 需要管理员权限；修改前提示用户，退出时可选恢复原值。

### 5.4 调度器
- 调度单位：TCP 连接、UDP 五元组流。
- 策略：按实时吞吐加权 + 最少活跃流量；可选轮询。
- **按目标粘滞**：同一个域名（或 IP）在一段时间内固定走一条线（一致性哈希 + TTL），避免登录态、风控、校园网认证出问题。
- 出口不可用时自动跳过；全部不可用时回落到系统默认路由。

### 5.5 出口层（Dialer）
- 每张网卡一个 Dialer：bind 本地地址 + `IP_UNICAST_IF`（IPv6 用 `IPV6_UNICAST_IF`），参数是网络字节序的网卡索引。
- 按目标地址的协议族选择本地地址；网卡没有 IPv6 时只解析 A 记录，或跳过这张网卡。

### 5.6 DNS
- 尽量"从哪条线解析就从哪条线连接"，避免 CDN 分配到另一条线上的慢节点。
- 简单方案：统一走 DoH；进阶：按出口网卡各自查询。

### 5.7 UDP / QUIC
- 阶段 1：SOCKS5 UDP ASSOCIATE 可以先不做，或直接拦截 UDP 443，迫使浏览器回退到 TCP。
- 阶段 2：支持 UDP，按五元组粘滞到同一出口。

### 5.8 分段下载器（加分功能）
- HTTP Range 把单个大文件切成多段，分配到不同出口并发下载后合并，让单个文件也能跑满两条线。

## 6. 技术栈（待确认）

- **Go（推荐用于快速出 MVP）**：wintun、gVisor netstack 都有成熟绑定，可参考 sing-box、mihomo 的源码（网卡绑定、TUN、协议栈的实现）。
- **Rust（性能和体积更好）**：tun-rs / wintun 绑定、smoltcp 或 netstack 方案、tokio。
- 开始前和我确认用哪一个。

## 7. 里程碑

### M0：Mihomo 原型验证（不写核心代码）
- 写一个小工具或脚本：识别 WLAN 和 USB 网卡的实际名称，生成 mihomo 配置片段：
  - 两个 `type: direct` 出站，分别设 `interface-name`
  - 代理节点按网卡各复制一份（`节点X-WLAN`、`节点X-USB`）
  - `load-balance` 策略组，`strategy: consistent-hashing`，带健康检查 url/interval
  - 规则：`GEOIP,CN,并线直连`，`MATCH,并线代理`
- 验收：Mihomo 面板的连接页里能看到两个出站都有流量；多线程下载总速度明显超过 50M。

### M1：MVP（SOCKS5 + 按连接分流）
- 网卡发现与筛选（5.1），出口 Dialer（5.5），轮询调度，SOCKS5（仅 TCP）入口，双向中继。
- 命令行程序，日志打印每个连接选中的网卡。
- 验收：浏览器配置 SOCKS5 后正常上网；用多线程下载器测速，两张网卡都有流量，总速度接近两条线之和。

### M2：可用性
- 热插拔、健康检查、加权调度、按目标粘滞、自动设置跃点数、HTTP 代理入口、系统代理开关。

### M3：分段下载器
- `bond-get <url>`：Range 分段 + 多出口并发 + 断点续传。

### M4：TUN 全局模式
- wintun + 用户态协议栈，接管全局流量；UDP/QUIC 支持；排除自身 TUN；规则分流（可选兼容 mihomo 规则格式）。

### M5：图形界面
- 网卡列表（勾选注册）、每条线路的实时速率曲线、连接列表（目标、出口、流量）。

## 8. 测试方法

- 叠加验证（先关掉 Clash 的 TUN）：
  ```powershell
  $wlan = "<WLAN 的 IPv4>"
  $usb  = "<USB 网卡的 IPv4>"
  $url  = "https://mirrors.tuna.tsinghua.edu.cn/<任意几 GB 的文件>"
  Start-Process cmd "/k title WLAN & curl.exe -4 --interface $wlan -o NUL $url"
  Start-Process cmd "/k title USB & curl.exe -4 --interface $usb -o NUL $url"
  ```
  两个窗口都稳定在 5–6 MB/s 左右，说明叠加成立。
- 每个里程碑都要在真实的双网卡环境下验证，并记录各出口的流量分布。

## 9. 给 Claude Code 的工作约定

- 目标平台是 Windows；涉及 Win32 API（`GetAdaptersAddresses`、`IP_UNICAST_IF`、`NotifyIpInterfaceChange`、wintun）时要写清楚需要的权限。
- 修改系统设置（跃点数、路由、系统代理）的代码必须有确认提示和恢复逻辑；未经我同意，不要在我的机器上直接执行这类命令。
- 不要硬编码网卡名称和 IP。
- 每完成一个里程碑：说明怎么运行、怎么验证，并给出下一步建议。
- 提醒：学校可能禁止共享上网，这是个人学习项目，默认只在本机使用。
