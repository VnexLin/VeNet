# Wintun 0.14.1

VeNet 自己的虚拟网卡（[crates/venet-core/src/vnic.rs](../../crates/venet-core/src/vnic.rs)）使用的 Wintun 动态库。

| 项目 | 值 |
|---|---|
| 来源 | https://www.wintun.net/builds/wintun-0.14.1.zip |
| zip 的 SHA-256 | `07c256185d6ee3652e09fa55c0b673e2624b565e02c4b9091c79ca7d2f24ef51` |
| 使用的文件 | zip 内的 `wintun/bin/amd64/wintun.dll`（427,552 字节）→ `amd64/wintun.dll` |
| 签名 | Authenticode 有效，签名者 WireGuard LLC |
| 许可 | 预编译二进制许可，见 [LICENSE.txt](LICENSE.txt)：允许随软件分发未经修改的 DLL |
| 获取日期 | 2026-11-28 |

`wintun.h` 是同一 zip 里的头文件，只用来对照函数签名。

运行时查找顺序：先找 `venet-core.exe` 所在目录；调试版本再找这里的 `amd64/wintun.dll`。打包（M5）时要把 DLL 放到 `venet-core.exe` 旁边。

> 安全提示：服务以 SYSTEM 身份加载这个 DLL。正式安装时 DLL 必须放在普通用户不可写的目录（例如 Program Files）。调试时从源码目录加载，这和调试服务直接运行 `target\debug\venet-core.exe` 的风险相同，只适合本机开发。
