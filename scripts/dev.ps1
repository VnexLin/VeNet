<#
.SYNOPSIS
  启动 VeNet 调试环境。

.DESCRIPTION
  模式：
    app     （默认）编译内核 → 在新窗口以控制台模式运行内核（调试日志）→ 启动 Tauri 开发窗口。
             关闭 Tauri 窗口或按 Ctrl+C 后，脚本会请求内核正常退出（恢复系统代理、把 Clash 切回 DIRECT）。
    web     同上，但不启动 Tauri，只启动 Vite，并在浏览器中打开已带令牌的调试页面。
    core    只编译并在当前窗口运行内核（调试日志），Ctrl+C 正常退出。
    service 编译内核（服务未运行时），不启动控制台内核，Tauri 开发窗口连接已安装的 VeNet 服务（使用 %ProgramData%\VeNet）。

  控制台模式的数据都放在项目内的 .dev-data，不修改任何全局设置；
  环境变量只对本脚本启动的进程生效。控制台内核没有管理员权限，不能调整跃点数。

.EXAMPLE
  .\scripts\dev.ps1
  .\scripts\dev.ps1 -Mode web
  .\scripts\dev.ps1 -Mode core -Log trace
  .\scripts\dev.ps1 -NoBuild
#>
[CmdletBinding()]
param(
    [ValidateSet('app', 'web', 'core', 'service')]
    [string]$Mode = 'app',
    # 内核日志级别（VENET_LOG）：error / warn / info / debug / trace
    [string]$Log = 'debug',
    # 跳过 cargo build（内核已是最新时使用）
    [switch]$NoBuild,
    # web 模式下不自动打开浏览器
    [switch]$NoOpen
)

$ErrorActionPreference = 'Stop'
$Root = Split-Path -Parent $PSScriptRoot
$DataDir = Join-Path $Root '.dev-data'
$CoreExe = Join-Path $Root 'target\debug\venet-core.exe'
$AppDir = Join-Path $Root 'app'
$ControlPort = 47821
$VitePort = 1420

# 本进程访问 127.0.0.1 时不走系统代理（只影响本脚本进程）
[System.Net.WebRequest]::DefaultWebProxy = New-Object System.Net.WebProxy

function Write-Step([string]$msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
function Write-Warn([string]$msg) { Write-Host "警告：$msg" -ForegroundColor Yellow }
function Stop-WithError([string]$msg) { Write-Host "错误：$msg" -ForegroundColor Red; exit 1 }

function Assert-Tool([string]$name, [string]$hint) {
    if (-not (Get-Command $name -ErrorAction SilentlyContinue)) { Stop-WithError "找不到 $name。$hint" }
}

function Get-ServiceState {
    $svc = Get-Service -Name 'VeNetCore' -ErrorAction SilentlyContinue
    if ($null -eq $svc) { return 'NotInstalled' }
    return [string]$svc.Status
}

function Test-PortBusy([int]$port) {
    $c = Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort $port -State Listen -ErrorAction SilentlyContinue
    return $null -ne $c
}

function Invoke-Checked([string]$what, [scriptblock]$block) {
    & $block
    if ($LASTEXITCODE -ne 0) { Stop-WithError "$what 失败（退出码 $LASTEXITCODE）" }
}

function Get-DevToken {
    (Get-Content (Join-Path $DataDir 'control.json') -Raw | ConvertFrom-Json).token
}

# ---- 前置检查 ---------------------------------------------------------------
Assert-Tool 'cargo' '请安装 Rust（rustup，MSVC 工具链）。'
if ($Mode -ne 'core') {
    Assert-Tool 'pnpm' '请安装 pnpm。'
    if (-not (Test-Path (Join-Path $AppDir 'node_modules'))) {
        Write-Step '首次运行：安装前端依赖（存放在项目内的 .pnpm-store）'
        Invoke-Checked 'pnpm install' { pnpm --dir $AppDir install }
    }
}

$serviceState = Get-ServiceState
if ($Mode -eq 'service') {
    if ($serviceState -eq 'NotInstalled') {
        Write-Warn 'VeNet 服务尚未安装。开发窗口打开后可在“设置 → 内核服务”中安装。'
    } elseif ($serviceState -ne 'Running') {
        Write-Warn "VeNet 服务当前状态：$serviceState。可在界面中打开“接管网络”或在设置中启动服务。"
    }
} else {
    if ($serviceState -eq 'Running') {
        Stop-WithError "VeNet 服务正在运行，会占用控制端口 $ControlPort。请先在界面设置中停止服务，或使用 -Mode service 连接已安装的服务。"
    }
    if (Test-PortBusy $ControlPort) {
        $owner = (Get-NetTCPConnection -LocalAddress 127.0.0.1 -LocalPort $ControlPort -State Listen | Select-Object -First 1).OwningProcess
        $name = (Get-Process -Id $owner -ErrorAction SilentlyContinue).ProcessName
        Stop-WithError "控制端口 $ControlPort 已被进程 $name（PID $owner）占用，可能已有一个调试内核在运行。"
    }
}

# 前端开发服务器（Vite，端口 1420）只能有一个：常见于另一个 dev.cmd 窗口还开着。
# Vite 同样会拒绝启动，但它的报错不说明是谁占用，这里提前给出进程信息。
if ($Mode -ne 'core') {
    $vite = Get-NetTCPConnection -LocalPort $VitePort -State Listen -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($null -ne $vite) {
        $p = Get-CimInstance Win32_Process -Filter "ProcessId=$($vite.OwningProcess)" -ErrorAction SilentlyContinue
        $what = if ($p) { "$($p.Name)（PID $($p.ProcessId)）：$($p.CommandLine)" } else { "PID $($vite.OwningProcess)" }
        Stop-WithError "前端端口 $VitePort 已被占用：$what`n通常是另一个 dev.cmd 窗口还在运行，请先关闭它（在那个窗口按 Ctrl+C），再重新运行。"
    }
}

# ---- 编译内核 ---------------------------------------------------------------
# service 模式也要编译：界面安装服务时用的就是 target\debug\venet-core.exe。
# 服务运行时这个文件被锁定，无法覆盖，此时跳过并提示。
$buildCore = -not $NoBuild
if ($buildCore -and $Mode -eq 'service' -and $serviceState -eq 'Running') {
    Write-Warn '服务正在运行，venet-core.exe 被锁定，跳过编译内核。要使用新代码，请先在界面中停止服务，再重新运行本脚本，然后在设置里点“重新安装”。'
    $buildCore = $false
}
if ($buildCore) {
    Write-Step '编译内核（cargo build -p venet-core）'
    Push-Location $Root
    try {
        Invoke-Checked 'cargo build' { cargo build -p venet-core }
    } finally {
        Pop-Location
    }
}
if ($Mode -ne 'service' -and -not (Test-Path $CoreExe)) { Stop-WithError "找不到 $CoreExe，请去掉 -NoBuild 重新运行。" }

# ---- core 模式：当前窗口运行 ------------------------------------------------
if ($Mode -eq 'core') {
    Write-Step "以控制台模式运行内核（数据目录 $DataDir，日志 $Log）。按 Ctrl+C 停止。"
    $env:VENET_LOG = $Log
    & $CoreExe run --data-dir $DataDir
    exit $LASTEXITCODE
}

# ---- 其余模式：新窗口运行内核 + 前端 ----------------------------------------
$coreProc = $null
try {
    if ($Mode -ne 'service') {
        Write-Step "在新窗口启动调试内核（数据目录 .dev-data，日志 $Log）"
        # 内核窗口里按 Ctrl+C 同样会正常退出
        $inner = "`$host.UI.RawUI.WindowTitle = 'VeNet 内核（调试）'; `$env:VENET_LOG = '$Log'; & '$CoreExe' run --data-dir '$DataDir'; Write-Host ''; Write-Host '内核已退出，按回车关闭窗口'; [void](Read-Host)"
        $coreProc = Start-Process -FilePath 'powershell.exe' -ArgumentList @('-NoProfile', '-NoLogo', '-Command', $inner) -PassThru

        # 等内核开始监听控制端口
        $deadline = (Get-Date).AddSeconds(20)
        while (-not (Test-PortBusy $ControlPort)) {
            if ($coreProc.HasExited) { Stop-WithError '内核启动失败，请查看内核窗口中的错误信息。' }
            if ((Get-Date) -gt $deadline) { Stop-WithError '等待内核启动超时。' }
            Start-Sleep -Milliseconds 300
        }
        Write-Step "内核已就绪：http://127.0.0.1:$ControlPort"
        # 让 Tauri 前端读取同一个数据目录里的控制文件（只对子进程生效）
        $env:VENET_DATA_DIR = $DataDir
    }

    if ($Mode -eq 'web') {
        $url = "http://localhost:1420/?devToken=$(Get-DevToken)"
        Write-Step "启动 Vite。浏览器调试地址：$url"
        if (-not $NoOpen) {
            Start-Job -ScriptBlock {
                param($u)
                [System.Net.WebRequest]::DefaultWebProxy = New-Object System.Net.WebProxy
                for ($i = 0; $i -lt 60; $i++) {
                    try { Invoke-WebRequest -Uri 'http://localhost:1420/' -UseBasicParsing -TimeoutSec 1 | Out-Null; break } catch { Start-Sleep -Milliseconds 500 }
                }
                Start-Process $u
            } -ArgumentList $url | Out-Null
        }
        pnpm --dir $AppDir dev
    } else {
        Write-Step '启动 Tauri 开发窗口（首次编译需要几分钟）'
        pnpm --dir $AppDir tauri dev
    }
} finally {
    if ($null -ne $coreProc -and -not $coreProc.HasExited) {
        Write-Step '停止调试内核'
        # 先请求内核正常退出：它会关闭接管、恢复系统代理、把 Clash 切回 DIRECT
        try {
            Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:$ControlPort/api/v1/shutdown" `
                -Headers @{ Authorization = "Bearer $(Get-DevToken)" } -TimeoutSec 5 | Out-Null
        } catch {
            Write-Warn "请求内核正常退出失败：$($_.Exception.Message)"
        }
        $deadline = (Get-Date).AddSeconds(10)
        while ((Test-PortBusy $ControlPort) -and (Get-Date) -lt $deadline) { Start-Sleep -Milliseconds 200 }
        if (Test-PortBusy $ControlPort) { Write-Warn '内核未在 10 秒内退出，强制结束。' }
        # 关闭内核窗口（以及其中可能仍在运行的内核）
        Get-CimInstance Win32_Process -Filter "ParentProcessId = $($coreProc.Id)" -ErrorAction SilentlyContinue |
            ForEach-Object { Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }
        Stop-Process -Id $coreProc.Id -Force -ErrorAction SilentlyContinue
    }
    Get-Job -ErrorAction SilentlyContinue | Remove-Job -Force -ErrorAction SilentlyContinue
}
