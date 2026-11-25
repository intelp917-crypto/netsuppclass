<#
.SYNOPSIS
    آزمون سرتاسری NetSupp: کشف → ثبت → تأیید → سلامت → تصویر بندانگشتی.

.DESCRIPTION
    کنسول را در حالت headless اجرا می‌کند، یک عامل محلی ثبت و اجرا می‌کند، دستگاه را
    تأیید می‌کند و نتیجه را بررسی می‌کند. در پایان همه فرایندهای ایجادشده بسته می‌شوند.

.PARAMETER KeepRunning
    فرایندها را پس از آزمون باز نگه می‌دارد (برای بررسی دستی رابط).

.EXAMPLE
    .\tools\e2e.ps1
#>
[CmdletBinding()]
param(
    [switch]$KeepRunning,
    [int]$TimeoutSeconds = 30
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$consoleExe = Join-Path $root 'target\debug\netsupp-console.exe'
$agentExe = Join-Path $root 'target\debug\netsupp-agent.exe'
$tmp = Join-Path $root '.tmp'

function Fail($message) {
    Write-Host "FAIL: $message" -ForegroundColor Red
    exit 1
}

function Ok($message) { Write-Host "OK:   $message" -ForegroundColor Green }

if (-not (Test-Path $consoleExe) -or -not (Test-Path $agentExe)) {
    Fail 'ابتدا بسازید: cargo build -p netsupp-console -p netsupp-agent'
}

# Clean slate
Get-Process netsupp-console, netsupp-agent -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Milliseconds 500
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force "$tmp\console", "$tmp\agent", "$tmp\agentdata" | Out-Null

$console = $null
$agent = $null
try {
    $console = Start-Process $consoleExe -ArgumentList '--headless', '--config', "$tmp\console" -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $state = $null
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 400
        try { $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state' -TimeoutSec 1 } catch { $state = $null }
        if ($state) { break }
    }
    if (-not $state) { Fail 'کنسول در زمان مقرر پاسخ نداد (پورت 47830)' }
    Ok "کنسول بالا آمد (کد ثبت: $($state.snapshot.enrollment_code))"

    $code = $state.snapshot.enrollment_code
    $cfgJson = @{
        device_name = 'رایانه آزمایشگاه ۱'
        session_port = 47824
        data_dir = (Join-Path $tmp 'agentdata')
        activity_notifications = $true
    } | ConvertTo-Json
    # Write without a BOM: most JSON parsers (including the agent's) reject one.
    [System.IO.File]::WriteAllText("$tmp\agent\agent.json", ($cfgJson | Out-String), (New-Object System.Text.UTF8Encoding $false))

    & $agentExe --config "$tmp\agent" enroll --code $code | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'ثبت عامل ناموفق بود' }
    Ok 'عامل ثبت شد'

    $agent = Start-Process $agentExe -ArgumentList '--config', "$tmp\agent", 'run' -PassThru -WindowStyle Hidden

    # Discovery
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $device = $null
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        if ($state.snapshot.devices.Count -gt 0) { $device = $state.snapshot.devices[0]; break }
    }
    if (-not $device) { Fail 'دستگاه کشف نشد' }
    if ($device.presence -ne 'pending') { Fail "وضعیت اولیه باید pending باشد، بود: $($device.presence)" }
    Ok "دستگاه کشف شد: $($device.name) [$($device.id)]"

    # Approve
    $body = @{ authorized = $true } | ConvertTo-Json
    Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/authorize" `
        -ContentType 'application/json' -Body $body | Out-Null
    Ok 'دستگاه تأیید شد'

    # Health + thumbnail
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $thumbBytes = 0
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 700
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        $thumbPath = Join-Path $tmp 'thumb.jpg'
        try {
            Invoke-WebRequest "http://127.0.0.1:47830/api/device/$($device.id)/thumbnail" -OutFile $thumbPath -TimeoutSec 2 | Out-Null
            $thumbBytes = (Get-Item $thumbPath).Length
        } catch { $thumbBytes = 0 }
        if ($device.connected -and $device.watching -and $thumbBytes -gt 1000) { break }
    }

    if (-not $device.connected) { Fail 'دستگاه متصل نشد' }
    Ok "اتصال برقرار شد؛ CPU: $($device.cpu_fa)، حافظه: $($device.memory_fa)، کاربر: $($device.user)"
    if ($device.watching -and $thumbBytes -gt 1000) {
        Ok "تصویر بندانگشتی دریافت شد ($thumbBytes بایت)"
    } else {
        Fail "تصویر بندانگشتی دریافت نشد (watching=$($device.watching), bytes=$thumbBytes)"
    }

    # Audit chain
    $auditPath = Join-Path $tmp 'console\audit.jsonl'
    if (Test-Path $auditPath) {
        Ok "گزارش حسابرسی: $((Get-Content $auditPath).Count) رکورد"
    }

    Write-Host ''
    Ok 'همه بررسی‌ها موفق بود'
}
finally {
    if (-not $KeepRunning) {
        if ($agent -and -not $agent.HasExited) { Stop-Process -Id $agent.Id -Force -ErrorAction SilentlyContinue }
        if ($console -and -not $console.HasExited) { Stop-Process -Id $console.Id -Force -ErrorAction SilentlyContinue }
        Get-Process netsupp-console, netsupp-agent -ErrorAction SilentlyContinue | Stop-Process -Force
    }
}
