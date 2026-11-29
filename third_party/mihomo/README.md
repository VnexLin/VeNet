# mihomo v1.19.34（内置代理内核）

VeNet 的“内置内核”模式把 mihomo 作为子进程运行，由 VeNet 内核服务生成配置、启动和守护（见 `crates/venet-core/src/kernel.rs`）。

| 项目 | 值 |
|---|---|
| 来源 | https://github.com/MetaCubeX/mihomo/releases/tag/v1.19.34 （发布于 2026-11-11） |
| 文件 | `mihomo-windows-amd64-v1-v1.19.34.zip`，22,417,367 字节 |
| zip 的 SHA-256 | `703e325bfeee582f874b06d054eaae55ab7c194645d1835411685aafa85da5ea`（与 GitHub 发布页公布的 digest 一致） |
| 使用的文件 | zip 内 `mihomo-windows-amd64-v1.exe` → 本目录 `mihomo.exe` |
| exe 的 SHA-256 | `513ec525d782e29e00dd92b25f25623b3811a9b2fc5c51d95e1190bcc7fa0d3c`（61,192,704 字节，无 Authenticode 签名，官方构建即如此） |
| 许可 | **GPL-3.0**，见 [LICENSE](LICENSE)：取自 v1.19.34 标签的 `LICENSE`（35,149 字节，SHA-256 `3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986`） |
| 对应源码 | https://github.com/MetaCubeX/mihomo/tree/v1.19.34 |

`mihomo.exe` 太大，不放进 git（已在 .gitignore 中）。在新机器上恢复：从上面的发布页下载同名 zip，核对 SHA-256 后，把其中的 exe 改名为 `mihomo.exe` 放到本目录。

运行时查找顺序：先找 `venet-core.exe` 所在目录的 `mihomo.exe`；调试版本再找本目录。

`amd64-v1` 是兼容旧 CPU 的构建；如果需要更高性能，可以换成同版本的 `amd64`（v3）构建，记得更新上表。

注意：仓库默认分支 `Main` 上的 `LICENSE` 是一份 MIT 文本（GitHub 页面也因此显示 MIT），但发布版本对应的源码标签中是 GPL-3.0，以标签为准。分发 `mihomo.exe` 时需附带该许可证，并指明对应源码位置（发布包中的 `licenses/mihomo-LICENSE.txt` 与 README 已包含）。VeNet 以独立进程运行它、通过命名管道通信，不链接其代码。
