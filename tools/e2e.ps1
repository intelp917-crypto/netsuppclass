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
        activity_notifications = $false
    } | ConvertTo-Json
    # Write without a BOM: most JSON parsers (including the agent's) reject one.
    [System.IO.File]::WriteAllText("$tmp\agent\agent.json", ($cfgJson | Out-String), (New-Object System.Text.UTF8Encoding $false))

    & $agentExe --config "$tmp\agent" enroll --code $code | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'ثبت عامل ناموفق بود' }
    Ok 'عامل ثبت شد'

    $agent = Start-Process $agentExe -ArgumentList '--config', "$tmp\agent", '--no-tray', 'run' -PassThru -WindowStyle Hidden

    # Discovery
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $device = $null
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        if ($state.snapshot.devices.Count -gt 0) { $device = $state.snapshot.devices[0]; break }
    }
    if (-not $device) { Fail 'دستگاه کشف نشد' }
    Ok "دستگاه کشف شد: $($device.name) [$($device.id)]"

    if ($state.snapshot.auto_accept) {
        # Classroom mode (default): the enrollment code is the permission.
        if (-not $device.authorized) { Fail 'پذیرش خودکار فعال است ولی دستگاه مجاز نشد' }
        Ok 'دستگاه بدون هیچ تأییدی پذیرفته شد (حالت کلاس)'
    } else {
        if ($device.presence -ne 'pending') { Fail "وضعیت اولیه باید pending باشد، بود: $($device.presence)" }
        $body = @{ authorized = $true } | ConvertTo-Json
        Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/authorize" `
            -ContentType 'application/json' -Body $body | Out-Null
        Ok 'دستگاه تأیید شد'
    }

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

    # Broadcast (Phase 5): the console captures its own screen once per tick and
    # fans the frame out to every authorised session.
    $b = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/broadcast' `
        -ContentType 'application/json' -Body (@{ active = $true } | ConvertTo-Json)
    Start-Sleep -Seconds 4
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    $bcast = $state.snapshot.broadcast
    if (-not $bcast.active) { Fail 'پخش صفحه فعال نشد' }
    if ($bcast.viewers -lt 1) { Fail "هیچ دستگاهی فریم پخش دریافت نکرد (viewers=$($bcast.viewers))" }
    if ($bcast.seq -lt 1) { Fail 'هیچ فریمی ارسال نشد' }
    Ok "پخش صفحه فعال شد: $($bcast.seq) فریم برای $($bcast.viewers) دستگاه"
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/broadcast' `
        -ContentType 'application/json' -Body (@{ active = $false } | ConvertTo-Json) | Out-Null
    Start-Sleep -Milliseconds 800
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    if ($state.snapshot.broadcast.active) { Fail 'پخش صفحه متوقف نشد' }
    Ok 'پخش صفحه متوقف شد'

    # Group classroom actions: the overlay (class lock) must reach the agent and
    # the student must not have to confirm anything.
    $group = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/group/command' `
        -ContentType 'application/json' `
        -Body (@{ command = 'overlay'; title = 'آزمون'; body = 'آزمون در جریان است' } | ConvertTo-Json)
    if ($group.sent -lt 1) { Fail "فرمان گروهی ارسال نشد (sent=$($group.sent))" }
    Start-Sleep -Seconds 2
    # Invoke-RestMethod on PowerShell 5.1 decodes JSON without a charset as
    # Latin-1, so Persian fields come back as mojibake. Read the agent's own
    # UTF-8 audit log instead: it proves the command actually ran there.
    $agentAudit = Join-Path $tmp 'agentdata\audit.jsonl'
    if (-not (Test-Path $agentAudit)) { Fail 'گزارش حسابرسی عامل ساخته نشد' }
    # The agent keeps the log open in append mode, so share read/write access.
    $stream = [System.IO.File]::Open($agentAudit, 'Open', 'Read', 'ReadWrite')
    $reader = New-Object System.IO.StreamReader($stream, [System.Text.Encoding]::UTF8)
    $agentText = $reader.ReadToEnd()
    $reader.Close()
    $stream.Close()
    if ($agentText -notmatch 'پوشش') { Fail 'پوشش تمام‌صفحه روی عامل اجرا نشد' }
    Ok "قفل کلاس روی $($group.sent) دستگاه اعمال شد (بدون تأیید دانش‌آموز)"
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/group/command' `
        -ContentType 'application/json' -Body (@{ command = 'overlay_off' } | ConvertTo-Json) | Out-Null
    Start-Sleep -Milliseconds 600

    # Attendance sheet
    # -UseBasicParsing: PowerShell 5.1 otherwise hands text responses to the IE
    # engine, which can block for minutes on a machine that never ran IE.
    $csv = Invoke-WebRequest 'http://127.0.0.1:47830/api/attendance.csv' -UseBasicParsing -TimeoutSec 5
    if ($csv.StatusCode -ne 200 -or $csv.Content.Length -lt 20) { Fail 'گزارش حضور ساخته نشد' }
    Ok "گزارش حضور دریافت شد ($($csv.Content.Length) نویسه)"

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
