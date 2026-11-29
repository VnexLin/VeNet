<#
.SYNOPSIS
  把已编译的 release 版本打包成便携版 zip（不需要安装任何额外工具）。

.DESCRIPTION
  先编译：
    cargo build --release -p venet-core
    pnpm --dir app tauri build --no-bundle
  然后运行本脚本。输出在 release\VeNet-<版本>-portable-x64\ 和同名 .zip。
  内容：VeNet.exe、venet-core.exe、mihomo.exe、wintun.dll、许可证、README.txt（使用说明）、SHA256SUMS.txt。
  文件名都用英文：PowerShell 5.1 的 Compress-Archive 不能正确保存中文文件名。
  NSIS 安装包需要 Tauri 下载 NSIS 工具，属于全局改动，未包含在本脚本里。
#>
$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Version = (Get-Content (Join-Path $Root 'app\src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
$Name = "VeNet-$Version-portable-x64"
$Out = Join-Path $Root "release\$Name"

$files = @{
    'VeNet.exe'       = 'target\release\VeNet.exe'
    'venet-core.exe'  = 'target\release\venet-core.exe'
    'mihomo.exe'      = 'third_party\mihomo\mihomo.exe'
    'wintun.dll'      = 'third_party\wintun\amd64\wintun.dll'
}
foreach ($f in $files.Values) {
    if (-not (Test-Path (Join-Path $Root $f))) { throw "缺少 $f，请先编译（见脚本说明）" }
}

if (Test-Path $Out) { Remove-Item -Recurse -Force $Out }
New-Item -ItemType Directory -Force (Join-Path $Out 'licenses') | Out-Null
foreach ($k in $files.Keys) { Copy-Item (Join-Path $Root $files[$k]) (Join-Path $Out $k) }
Copy-Item (Join-Path $Root 'third_party\mihomo\LICENSE') (Join-Path $Out 'licenses\mihomo-LICENSE.txt')
Copy-Item (Join-Path $Root 'third_party\wintun\LICENSE.txt') (Join-Path $Out 'licenses\wintun-LICENSE.txt')

$readme = @"
VeNet $Version（便携版，Windows x64）

文件
  VeNet.exe        界面（普通权限运行）
  venet-core.exe   内核，安装为 Windows 服务 VeNetCore（SYSTEM）
  mihomo.exe       内置代理内核 mihomo v1.19.34（GPL-3.0，未修改的官方构建，源码见 https://github.com/MetaCubeX/mihomo/tree/v1.19.34）
  wintun.dll       Wintun 0.14.1（WireGuard LLC，用于 VeNet 虚拟网卡）
  licenses\        第三方许可证
  SHA256SUMS.txt   各文件的 SHA-256

使用
  1. 把整个文件夹放到普通用户不可写的位置，建议 C:\Program Files\VeNet。
     内核服务以 SYSTEM 身份运行并加载 mihomo.exe 和 wintun.dll，放在用户可写的目录有被替换的风险。
  2. 运行 VeNet.exe，在“设置 → 内核服务”中安装服务（会弹出 UAC）。
  3. 网卡页注册校园网 WLAN 和手机 USB 共享网卡；或在“订阅”页添加订阅，切换到「内置内核」模式。
  4. 打开侧边栏的“接管网络”。

卸载
  在“设置 → 内核服务”中删除服务（会恢复系统代理、跃点数、Clash Verge 脚本，并删除 VeNet 虚拟网卡），
  在“设置 → 启动”中关闭开机自启，然后删除本文件夹。数据目录：%ProgramData%\VeNet。

报错码说明见项目的 docs\ERRORS.md。
"@
Set-Content -Path (Join-Path $Out 'README.txt') -Value $readme -Encoding utf8

$sums = Get-ChildItem -File -Recurse $Out | Where-Object { $_.Name -ne 'SHA256SUMS.txt' } | ForEach-Object {
    $rel = $_.FullName.Substring($Out.Length + 1)
    "{0}  {1}" -f (Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower(), $rel
}
Set-Content -Path (Join-Path $Out 'SHA256SUMS.txt') -Value $sums -Encoding utf8

$zip = "$Out.zip"
if (Test-Path $zip) { Remove-Item -Force $zip }
Compress-Archive -Path $Out -DestinationPath $zip
Write-Host "已生成：$Out"
Write-Host "已生成：$zip"
