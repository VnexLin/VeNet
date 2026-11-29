# VeNet

Windows 网络并线工具：把不同连接分配到多张网卡（例如校园网 WLAN + 手机 USB 共享），叠加带宽；内置 mihomo 内核，可在同一个应用里完成订阅、分流与代理。

> 按连接调度，没有中转服务器：单个连接的速度上限仍是一条线路，多线程下载、多标签浏览等多连接场景才能叠加。

## 功能

**多网卡并线**
- 自动发现网卡并给出推荐，手动注册参与并线的网卡；虚拟网卡（TUN / VPN / 虚拟机）禁止注册，避免环路
- 新连接按轮询分配到各张网卡，出站绑定网卡（`IP_UNICAST_IF`），不受系统路由和其他 TUN 影响
- 出口健康检查与故障转移：定期探测每张网卡能否出网，无法出网的网卡自动让位，恢复后重新加入
- 域名经所选网卡自己的 DNS 解析；局域网、本机及 VPN / Tailscale 网段直接走系统路由
- 手机 USB 共享可自动调高跃点数，防止整机流量走手机；删除注册时还原
- 手机重新插拔后自动识别并重新绑定

**接管网络**
- 一个开关接管 / 还原，四种模式：
  - **系统模式**：Windows 系统代理指向 VeNet
  - **内置内核**：mihomo 按规则分流，代理流量发往节点，直连流量由 VeNet 并线（系统代理或 TUN）
  - **Clash Verge / Clash Mi 联动**：在已有 Clash 客户端后面接管直连流量
- 开启前检测冲突（其他系统代理、TUN、正在运行的 Clash）并确认
- 所有系统改动先备份，关闭接管、删除服务或卸载时原样还原

**内置内核（mihomo）**
- 订阅：链接或粘贴导入、更新、切换、定时更新，显示流量与到期时间
- 代理面板：策略组与节点、测延迟、选择节点、规则列表、连接管理；规则 / 全局 / 直连即时切换
- 订阅增强：规则编辑（前置 / 后置 / 停用）、全局扩展配置（YAML）与扩展脚本（JS）、最终配置预览
- TUN、局域网共享、完整 DNS 覆写；可选让代理节点连接也经 VeNet 并线
- 未接管时待机，仍可查看节点、测速和选择

**本地代理入口**
- `127.0.0.1:10823`（可改），同一端口支持 HTTP 与 SOCKS5（含 UDP）

**界面与运行**
- 概览（实时速率、每条线路状态）、连接、日志、网卡、订阅、代理、设置
- 浅色 / 深色 / 跟随系统
- 内核作为 Windows 服务运行，界面以普通权限运行；开机自启、静默启动、托盘
- 报错带编号（`VN-…`），可按编号查文档

## 系统要求

- Windows 10 / 11 x64
- 安装内核服务需要一次管理员授权

## 安装与使用

在 Releases 下载：

- `VeNet_<版本>_x64-setup.exe`：安装包（安装到 Program Files）
- `VeNet-<版本>-portable-x64.zip`：便携版

基本流程：安装内核服务 → 注册网卡 → 选择接管模式 → 打开“接管网络”。

详细说明见 [docs/USAGE.md](docs/USAGE.md)，报错码见 [docs/ERRORS.md](docs/ERRORS.md)。

## 技术栈

Rust（内核服务 `venet-core`）· Tauri 2 + Vue 3 + TypeScript + Naive UI（界面）· mihomo（内置代理内核）· Wintun

## 开发

```powershell
pnpm --dir app install
```

```powershell
.\dev.cmd
```

构建、调试、发布与控制接口见 [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)；架构、代码地图与进度见 [docs/HANDOFF.md](docs/HANDOFF.md)。

## 第三方组件

- [mihomo](https://github.com/MetaCubeX/mihomo)（GPL-3.0）：未修改的官方构建，作为独立进程运行；对应源码见 [v1.19.34](https://github.com/MetaCubeX/mihomo/tree/v1.19.34)
- [Wintun](https://www.wintun.net/)（WireGuard LLC）

许可证文本随发布包附在 `licenses/` 目录中。
