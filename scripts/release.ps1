<#
.SYNOPSIS
  一键生成发布产物：NSIS 安装包 + 便携版 zip，输出到 release\。

.DESCRIPTION
  1. cargo build --release -p venet-core
  2. 把 venet-core.exe、mihomo.exe、wintun.dll 和许可证放到 target\bundle-staging\
     （安装包从这里取文件；不直接引用 target\release，避免 Tauri 把文件复制到自身）
  3. pnpm --dir app tauri build --config src-tauri\tauri.bundle.json
     生成 target\release\bundle\nsis\VeNet_<版本>_x64-setup.exe
     （首次构建时 Tauri 会把 NSIS 工具下载到 %LOCALAPPDATA%\tauri，用户已同意）
  4. 复制安装包到 release\，并运行 package.ps1 生成便携版
  -NoInstaller：只生成便携版（不需要 NSIS）。
#>
[CmdletBinding()]
param([switch]$NoInstaller)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$Version = (Get-Content (Join-Path $Root 'app\src-tauri\tauri.conf.json') -Raw | ConvertFrom-Json).version
function Write-Step([string]$m) { Write-Host "==> $m" -ForegroundColor Cyan }
function Invoke-Checked([string]$what, [scriptblock]$b) {
    & $b
    if ($LASTEXITCODE -ne 0) { throw "$what 失败（退出码 $LASTEXITCODE）" }
}

Push-Location $Root
try {
    Write-Step '编译内核（release）'
    Invoke-Checked 'cargo build' { cargo build --release -p venet-core }

    Write-Step '准备安装包文件（target\bundle-staging）'
    $stage = Join-Path $Root 'target\bundle-staging'
    if (Test-Path $stage) { Remove-Item -Recurse -Force $stage }
    New-Item -ItemType Directory -Force (Join-Path $stage 'licenses') | Out-Null
    Copy-Item 'target\release\venet-core.exe' $stage
    Copy-Item 'third_party\mihomo\mihomo.exe' $stage
    Copy-Item 'third_party\wintun\amd64\wintun.dll' $stage
    Copy-Item 'third_party\mihomo\LICENSE' (Join-Path $stage 'licenses\mihomo-LICENSE.txt')
    Copy-Item 'third_party\wintun\LICENSE.txt' (Join-Path $stage 'licenses\wintun-LICENSE.txt')

    $outDir = Join-Path $Root 'release'
    New-Item -ItemType Directory -Force $outDir | Out-Null
    if ($NoInstaller) {
        Write-Step '编译界面（release，不打安装包）'
        Invoke-Checked 'tauri build' { pnpm --dir app tauri build --no-bundle }
    } else {
        Write-Step '编译界面并生成 NSIS 安装包'
        $cfg = Join-Path $Root 'app\src-tauri\tauri.bundle.json'
        Invoke-Checked 'tauri build' { pnpm --dir app tauri build --config $cfg }
        $setup = Get-ChildItem (Join-Path $Root 'target\release\bundle\nsis') -Filter "VeNet_${Version}_x64-setup.exe" | Select-Object -First 1
        if (-not $setup) { throw '没有找到生成的安装包' }
        Copy-Item $setup.FullName $outDir -Force
        Write-Host "安装包：$(Join-Path $outDir $setup.Name)"
    }

    Write-Step '生成便携版'
    & (Join-Path $PSScriptRoot 'package.ps1')
} finally {
    Pop-Location
}
