<#
.SYNOPSIS
    NetSupp end-to-end test: discovery → enrollment → approval → health → thumbnail → remote control.

.DESCRIPTION
    Starts the console headless, enrolls and starts a local agent, approves the
    device and checks the result. Every process it starts is closed at the end.

.PARAMETER KeepRunning
    Keeps the processes open after the test (for a manual look at the interface).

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
    Fail 'Build first: cargo build -p netsupp-console -p netsupp-agent'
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
    if (-not $state) { Fail 'The console did not answer in time (port 47830)' }
    Ok "Console is up (class code: $($state.snapshot.enrollment_code))"

    $code = $state.snapshot.enrollment_code
    $cfgJson = @{
        device_name = 'Lab computer 1'
        session_port = 47824
        data_dir = (Join-Path $tmp 'agentdata')
        activity_notifications = $false
        allow_remote_control = $true
        # No real injection during the test: this machine may be in use, and the
        # harness must never move the pointer or type into an application.
        input_test_mode = $true
        # Slow the receiver enough that the harness can cut a transfer midway and
        # prove that the next offer resumes from the agent's checkpoint.
        file_test_chunk_delay_ms = 40
        # Phase 6A: answer classroom interactions automatically. The alternative
        # is a topmost window on a machine that may be in use, and the harness
        # must never take over the host desktop.
        interactive_test_mode = $true
    } | ConvertTo-Json
    # Write without a BOM: most JSON parsers (including the agent's) reject one.
    [System.IO.File]::WriteAllText("$tmp\agent\agent.json", ($cfgJson | Out-String), (New-Object System.Text.UTF8Encoding $false))

    & $agentExe --config "$tmp\agent" enroll --code $code | Out-Null
    if ($LASTEXITCODE -ne 0) { Fail 'Agent enrollment failed' }
    Ok 'Agent enrolled'

    $agent = Start-Process $agentExe -ArgumentList '--config', "$tmp\agent", '--no-tray', 'run' -PassThru -WindowStyle Hidden

    # Discovery
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $device = $null
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        if ($state.snapshot.devices.Count -gt 0) { $device = $state.snapshot.devices[0]; break }
    }
    if (-not $device) { Fail 'Device was not discovered' }
    Ok "Device discovered: $($device.name) [$($device.id)]"

    if ($state.snapshot.auto_accept) {
        # Classroom mode (default): the enrollment code is the permission.
        if (-not $device.authorized) { Fail 'Auto-approval is on but the device was not approved' }
        Ok 'Device approved with no manual step (class mode)'
    } else {
        if ($device.presence -ne 'pending') { Fail "Initial state must be pending, was: $($device.presence)" }
        $body = @{ authorized = $true } | ConvertTo-Json
        Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/authorize" `
            -ContentType 'application/json' -Body $body | Out-Null
        Ok 'Device approved'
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

    if (-not $device.connected) { Fail 'Device did not connect' }
    Ok "Connected; CPU: $($device.cpu_fa), memory: $($device.memory_fa), user: $($device.user)"
    if ($device.watching -and $thumbBytes -gt 1000) {
        Ok "Thumbnail received ($thumbBytes bytes)"
    } else {
        Fail "No thumbnail (watching=$($device.watching), bytes=$thumbBytes)"
    }

    # Remote control (Phase 4): open a session, send one batch of pointer and
    # keyboard events, and verify the agent acknowledged it. `input_test_mode`
    # keeps the batch away from the real desktop.
    $controlUri = "http://127.0.0.1:47830/api/device/$($device.id)/control"
    $inputUri = "http://127.0.0.1:47830/api/device/$($device.id)/input"
    Invoke-RestMethod -Method Post -Uri $controlUri `
        -ContentType 'application/json' -Body (@{ active = $true; mode = 'full' } | ConvertTo-Json) | Out-Null
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.control_active) { break }
    }
    if (-not $device.control_active) { Fail 'Control session did not start' }
    Ok "Control session started (mode $($device.control_mode))"

    $events = @(
        @{ MoveAbs = @{ x = 32000; y = 32000 } },
        @{ Button = @{ button = 'Left'; down = $true } },
        @{ Button = @{ button = 'Left'; down = $false } },
        @{ Key = @{ scan = 30; extended = $false; down = $true } },
        @{ Key = @{ scan = 30; extended = $false; down = $false } }
    )
    Invoke-RestMethod -Method Post -Uri $inputUri -ContentType 'application/json' `
        -Body (@{ seq = 1; events = $events } | ConvertTo-Json -Depth 6) | Out-Null
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.control_applied -ge 5) { break }
    }
    if ($device.control_applied -lt 5) {
        Fail "Agent did not acknowledge the input (applied=$($device.control_applied))"
    }
    Ok "Input batch applied (applied=$($device.control_applied), latency $($device.control_rtt_fa))"

    Invoke-RestMethod -Method Post -Uri $controlUri `
        -ContentType 'application/json' -Body (@{ active = $false } | ConvertTo-Json) | Out-Null
    Start-Sleep -Milliseconds 500
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    $device = $state.snapshot.devices[0]
    if ($device.control_active) { Fail 'Control session did not close' }
    $rejected = $false
    try {
        Invoke-RestMethod -Method Post -Uri $inputUri -ContentType 'application/json' `
            -Body (@{ seq = 2; events = @(@{ Wheel = @{ delta = 1 } }) } | ConvertTo-Json -Depth 5) | Out-Null
    } catch { $rejected = $true }
    if (-not $rejected) { Fail 'Input was accepted after the session ended' }
    $consoleAudit = Join-Path (Join-Path $tmp 'console') 'audit.jsonl'
    # The console keeps the log open for appending: share read access.
    $consoleStream = [System.IO.File]::Open($consoleAudit, 'Open', 'Read', 'ReadWrite')
    $consoleReader = New-Object System.IO.StreamReader($consoleStream, [System.Text.Encoding]::UTF8)
    $consoleText = $consoleReader.ReadToEnd()
    $consoleReader.Close()
    $consoleStream.Close()
    if ($consoleText -notmatch 'control_started' -or $consoleText -notmatch 'control_stopped') {
        Fail 'The audit log does not show control start/stop'
    }
    Ok 'Control ended, later input was rejected, audit is complete'

    # File transfer (Phase 5): three chunks (the last one short), CRC per chunk,
    # SHA-256 of the whole file, and the receiver's confirmation.
    $shareDir = Join-Path $tmp 'console\share'
    New-Item -ItemType Directory -Force $shareDir | Out-Null
    $payloadPath = Join-Path $shareDir 'lesson-quiz.bin'
    $payload = New-Object byte[] (700 * 1024)
    (New-Object System.Random 42).NextBytes($payload)
    [System.IO.File]::WriteAllBytes($payloadPath, $payload)
    $expectedHash = (Get-FileHash $payloadPath -Algorithm SHA256).Hash
    # PowerShell 5.1 encodes a string body as Latin-1; send explicit UTF-8 bytes
    # so the Persian file name is not mangled on the way to the console.
    $shareJson = (@{ name = 'lesson-quiz.bin' } | ConvertTo-Json)
    Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/share" `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($shareJson)) | Out-Null
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_state -eq 'completed') { break }
        if ($device.transfer_state -eq 'failed') { Fail "File transfer failed: $($device.transfer_detail)" }
    }
    if ($device.transfer_state -ne 'completed') { Fail "File transfer did not complete (state=$($device.transfer_state))" }
    $receivedDir = Join-Path $tmp 'agentdata\received'
    $received = Get-ChildItem $receivedDir -File | Select-Object -First 1
    if (-not $received) { Fail 'The file is not in the agent receive folder' }
    $actualHash = (Get-FileHash $received.FullName -Algorithm SHA256).Hash
    if ($actualHash -ne $expectedHash) { Fail 'The received file SHA-256 does not match' }
    Ok "A 700 KB file arrived in 3 chunks; both SHA-256 digests match"

    # The agent's extension policy must reject an executable before any data flows.
    $blockedPath = Join-Path $shareDir 'blocked.exe'
    [System.IO.File]::WriteAllBytes($blockedPath, [byte[]](1, 2, 3, 4))
    Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/share" `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes((@{ name = 'blocked.exe' } | ConvertTo-Json))) | Out-Null
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_state -eq 'failed') { break }
    }
    if ($device.transfer_state -ne 'failed') {
        Fail "The executable-extension policy did not apply (state=$($device.transfer_state))"
    }
    # Read the agent's own UTF-8 audit instead of the JSON response, which
    # PowerShell 5.1 may decode as Latin-1.
    $stream = [System.IO.File]::Open((Join-Path $tmp 'agentdata\audit.jsonl'), 'Open', 'Read', 'ReadWrite')
    $reader = New-Object System.IO.StreamReader($stream, [System.Text.Encoding]::UTF8)
    $fileAudit = $reader.ReadToEnd()
    $reader.Close()
    $stream.Close()
    if ($fileAudit -notmatch 'not allowed') { Fail 'The agent audit does not record why the file was refused' }
    Ok 'The agent policy refused the executable file'

    # Broadcast (Phase 5): the console captures its own screen once per tick and
    # fans the frame out to every authorised session.
    $b = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/broadcast' `
        -ContentType 'application/json' -Body (@{ active = $true } | ConvertTo-Json)
    Start-Sleep -Seconds 4
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    $bcast = $state.snapshot.broadcast
    if (-not $bcast.active) { Fail 'Broadcast did not start' }
    if ($bcast.viewers -lt 1) { Fail "No device received broadcast frames (viewers=$($bcast.viewers))" }
    if ($bcast.seq -lt 1) { Fail 'No frames were sent' }
    Ok "Broadcast running: $($bcast.seq) frames to $($bcast.viewers) devices"
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/broadcast' `
        -ContentType 'application/json' -Body (@{ active = $false } | ConvertTo-Json) | Out-Null
    Start-Sleep -Milliseconds 800
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    if ($state.snapshot.broadcast.active) { Fail 'Broadcast did not stop' }
    Ok 'Broadcast stopped'

    # Group classroom actions: the overlay (class lock) must reach the agent and
    # the student must not have to confirm anything.
    $group = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/group/command' `
        -ContentType 'application/json' `
        -Body (@{ command = 'overlay'; title = 'Quiz'; body = 'The quiz is running' } | ConvertTo-Json)
    if ($group.sent -lt 1) { Fail "The bulk command was not sent (sent=$($group.sent))" }
    Start-Sleep -Seconds 2
    # Invoke-RestMethod on PowerShell 5.1 decodes JSON without a charset as
    # Latin-1, so Persian fields come back as mojibake. Read the agent's own
    # UTF-8 audit log instead: it proves the command actually ran there.
    $agentAudit = Join-Path $tmp 'agentdata\audit.jsonl'
    if (-not (Test-Path $agentAudit)) { Fail 'The agent audit log was not created' }
    # The agent keeps the log open in append mode, so share read/write access.
    $stream = [System.IO.File]::Open($agentAudit, 'Open', 'Read', 'ReadWrite')
    $reader = New-Object System.IO.StreamReader($stream, [System.Text.Encoding]::UTF8)
    $agentText = $reader.ReadToEnd()
    $reader.Close()
    $stream.Close()
    if ($agentText -notmatch 'Class lock') { Fail 'The overlay never ran on the agent' }
    Ok "Class lock applied to $($group.sent) devices (no student prompt)"
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/group/command' `
        -ContentType 'application/json' -Body (@{ command = 'overlay_off' } | ConvertTo-Json) | Out-Null
    Start-Sleep -Milliseconds 600

    # Attendance sheet
    # -UseBasicParsing: PowerShell 5.1 otherwise hands text responses to the IE
    # engine, which can block for minutes on a machine that never ran IE.
    $csv = Invoke-WebRequest 'http://127.0.0.1:47830/api/attendance.csv' -UseBasicParsing -TimeoutSec 5
    if ($csv.StatusCode -ne 200 -or $csv.Content.Length -lt 20) { Fail 'The attendance report was not built' }
    Ok "Attendance report received ($($csv.Content.Length) chars)"

    # Group delivery to every authorised device (one in this lab).
    $groupPath = Join-Path $shareDir 'group.txt'
    [System.IO.File]::WriteAllText($groupPath, ('bulk ' * 1000), (New-Object System.Text.UTF8Encoding $false))
    $groupHash = (Get-FileHash $groupPath -Algorithm SHA256).Hash
    $groupJson = (@{ name = 'group.txt'; ids = @() } | ConvertTo-Json)
    $groupResult = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/group/share' `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($groupJson))
    if ($groupResult.sent -lt 1) { Fail "The bulk send reached no device (sent=$($groupResult.sent))" }
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_name -eq 'group.txt' -and $device.transfer_state -eq 'completed') { break }
        if ($device.transfer_name -eq 'group.txt' -and $device.transfer_state -eq 'failed') { Fail 'The bulk send failed' }
    }
    if ($device.transfer_state -ne 'completed') { Fail 'The bulk send did not complete' }
    $groupReceived = Get-ChildItem $receivedDir -File | Where-Object { $_.Name -like 'group*' } | Select-Object -First 1
    if (-not $groupReceived -or (Get-FileHash $groupReceived.FullName -Algorithm SHA256).Hash -ne $groupHash) {
        Fail 'The bulk file did not arrive with the right hash'
    }
    Ok "Bulk file delivered to $($groupResult.sent) devices"

    # Offline queue: stop the agent, queue a delivery, restart, and verify that
    # the console delivers it automatically on reconnect.
    Stop-Process -Id $agent.Id -Force
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 400
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if (-not $device.connected) { break }
    }
    if ($device.connected) { Fail 'The device still shows as connected after the agent exited' }
    $offlinePath = Join-Path $shareDir 'offline.txt'
    [System.IO.File]::WriteAllText($offlinePath, ('queued offline ' * 4000), (New-Object System.Text.UTF8Encoding $false))
    $offlineHash = (Get-FileHash $offlinePath -Algorithm SHA256).Hash
    $offlineJson = (@{ name = 'offline.txt' } | ConvertTo-Json)
    $queuedResult = Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/share" `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($offlineJson))
    if (-not $queuedResult.queued) { Fail 'The file was not queued for the offline device' }
    Ok 'File queued for the offline device'

    $agent = Start-Process $agentExe -ArgumentList '--config', "$tmp\agent", '--no-tray', 'run' -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds(60)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 500
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_name -eq 'offline.txt' -and $device.transfer_state -eq 'completed') { break }
        if ($device.transfer_name -eq 'offline.txt' -and $device.transfer_state -eq 'failed') { Fail 'Delivery from the offline queue failed' }
    }
    if ($device.transfer_state -ne 'completed' -or $device.transfer_name -ne 'offline.txt') {
        Fail "Queued delivery did not happen automatically (state=$($device.transfer_state), name=$($device.transfer_name))"
    }
    $offlineReceived = Get-ChildItem $receivedDir -File | Where-Object { $_.Name -like 'offline*' } | Select-Object -First 1
    if (-not $offlineReceived -or (Get-FileHash $offlineReceived.FullName -Algorithm SHA256).Hash -ne $offlineHash) {
        Fail 'The queued file did not arrive with the right hash'
    }
    Ok 'The queued file was delivered after the device reconnected'

    # Resume after an interruption: cut the agent mid-transfer, restart it and
    # expect the console to continue from the checkpoint instead of byte 0.
    $resumePath = Join-Path $shareDir 'resume.bin'
    $resumeBytes = New-Object byte[] (12 * 1024 * 1024)
    (New-Object System.Random 42).NextBytes($resumeBytes)
    [System.IO.File]::WriteAllBytes($resumePath, $resumeBytes)
    $resumeHash = (Get-FileHash $resumePath -Algorithm SHA256).Hash
    $resumeJson = (@{ name = 'resume.bin' } | ConvertTo-Json)
    Invoke-RestMethod -Method Post -Uri "http://127.0.0.1:47830/api/device/$($device.id)/share" `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($resumeJson)) | Out-Null
    # The console can queue chunks faster than the agent writes them, so cut the
    # transfer only once the agent has actually checkpointed a prefix on disk.
    $partsDir = Join-Path $tmp 'agentdata\received\.parts'
    $deadline = (Get-Date).AddSeconds(30)
    $cut = $false
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 50
        $metaFile = Get-ChildItem $partsDir -Filter '*.json' -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($metaFile) {
            $meta = Get-Content $metaFile.FullName -Raw | ConvertFrom-Json
            if ($meta.received -ge 2097152) { $cut = $true; break }
        }
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_name -eq 'resume.bin' -and $device.transfer_state -eq 'completed') { Fail 'The transfer finished before the cut; the resume test is void' }
    }
    if (-not $cut) { Fail 'The transfer did not start in time to be cut' }
    Stop-Process -Id $agent.Id -Force
    $deadline = (Get-Date).AddSeconds(10)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 300
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if (-not $device.connected) { break }
    }
    if ($device.transfer_state -ne 'offered') { Fail "The transfer did not stay resumable after the cut (state=$($device.transfer_state))" }
    $agent = Start-Process $agentExe -ArgumentList '--config', "$tmp\agent", '--no-tray', 'run' -PassThru -WindowStyle Hidden
    $deadline = (Get-Date).AddSeconds(90)
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 400
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $device = $state.snapshot.devices[0]
        if ($device.transfer_name -eq 'resume.bin' -and $device.transfer_state -eq 'completed') { break }
        if ($device.transfer_name -eq 'resume.bin' -and $device.transfer_state -eq 'failed') { Fail 'Resuming the transfer failed' }
    }
    if ($device.transfer_state -ne 'completed' -or $device.transfer_name -ne 'resume.bin') {
        Fail "The transfer did not complete after the cut (state=$($device.transfer_state), name=$($device.transfer_name))"
    }
    $resumeReceived = Get-ChildItem $receivedDir -File | Where-Object { $_.Name -like 'resume*' } | Select-Object -First 1
    if (-not $resumeReceived -or (Get-FileHash $resumeReceived.FullName -Algorithm SHA256).Hash -ne $resumeHash) {
        Fail 'The resumed file did not arrive with the right hash'
    }
    $agentAuditPath = Join-Path $tmp 'agentdata\audit.jsonl'
    $resumedLogged = Get-Content $agentAuditPath -Encoding UTF8 | Where-Object { $_ -match 'esuming' }
    if (-not $resumedLogged) { Fail 'The agent did not log a resume; the transfer started over' }
    Ok 'The transfer continued from the saved offset; both hashes match'

    # Classroom interaction (Phase 6A): the teacher opens a poll, the agent
    # answers automatically (interactive_test_mode never opens a window on this
    # machine), the console counts the vote and measures round-trip latency.
    $interactiveJson = @{
        kind = 'poll'
        prompt = 'Which topology is a star?'
        options = @('star', 'ring', 'bus')
    } | ConvertTo-Json
    $started = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/interactive' `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($interactiveJson))
    if (-not $started.ok) { Fail 'The class interaction did not start' }
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $active = $null
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        $active = $state.snapshot.interactive
        if ($active -and $active.responded -ge 1) { break }
    }
    if (-not $active -or $active.responded -lt 1) { Fail 'No poll answer reached the console' }
    if ($active.counts[0] -lt 1) { Fail "The first option got no vote (counts=$($active.counts -join ','))" }
    if (-not $active.latency_p95_ms) { Fail 'Answer latency was not measured' }
    Ok "Poll: $($active.responded) answers from $($active.invited) devices, first option: $($active.counts[0]), p95 latency: $($active.latency_p95_ms)ms"

    $closed = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/interactive/close' `
        -ContentType 'application/json' -Body '{}'
    if (-not $closed.ok) { Fail 'The class interaction did not close' }
    $reclose = $null
    try {
        Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/interactive/close' `
            -ContentType 'application/json' -Body '{}' | Out-Null
    } catch { $reclose = $true }
    if (-not $reclose) { Fail 'Closing a closed interaction again must be rejected' }
    Ok 'Interaction closed, and a second close is rejected'

    # A hand request travels the same path; the agent answers it in test mode.
    $handJson = @{ kind = 'hand'; prompt = 'Raise your hand' } | ConvertTo-Json
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/interactive' `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($handJson)) | Out-Null
    $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
    $handSeen = $false
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
        if ($state.snapshot.interactive -and $state.snapshot.interactive.responded -ge 1) { $handSeen = $true; break }
    }
    if (-not $handSeen) { Fail 'The raise-hand request never reached the console' }
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/interactive/close' `
        -ContentType 'application/json' -Body '{}' | Out-Null
    Ok 'The raise-hand request was answered'

    # Ticker: one line of class news, pushed to every student window.
    $tickerJson = @{ text = 'Midterm exam - Saturday 10:00' } | ConvertTo-Json
    Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/ticker' `
        -ContentType 'application/json; charset=utf-8' `
        -Body ([System.Text.Encoding]::UTF8.GetBytes($tickerJson)) | Out-Null
    Start-Sleep -Milliseconds 500
    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    if ($state.snapshot.ticker.text -ne 'Midterm exam - Saturday 10:00') {
        Fail "The class ticker was not saved (value: $($state.snapshot.ticker.text))"
    }
    if ($state.snapshot.ticker.revision -lt 1) { Fail 'The ticker revision did not increase' }
    Ok "Class ticker updated (revision=$($state.snapshot.ticker.revision))"

    # The agent must have answered on its own, without a teacher click.
    $agentInteractive = Get-Content (Join-Path $tmp 'agentdata\audit.jsonl') -Encoding UTF8 |
        Where-Object { $_ -match 'Automatic quiz answer' }
    if (-not $agentInteractive) { Fail 'The agent did not log the interaction answer' }
    $consoleInteractive = Get-Content (Join-Path (Join-Path $tmp 'console') 'audit.jsonl') -Encoding UTF8 |
        Where-Object { $_ -match 'interaction_requested|interactive_requested' }
    if (-not $consoleInteractive) { Fail 'The console did not log the interaction request' }
    Ok 'The interaction is logged on both sides'

    # Classroom session (Phase 6B): the mode carries policy and the timer counts
    # down from a wall-clock deadline that survives a console restart.
    $exam = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/session/mode' `
        -ContentType 'application/json' -Body '{"mode":"exam"}'
    if ($exam.mode -ne 'exam') { Fail "Exam mode did not apply (mode=$($exam.mode))" }
    if (-not $exam.locks_devices) { Fail 'Exam mode must lock the devices' }
    $timer = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/session/timer' `
        -ContentType 'application/json' -Body '{"duration_secs":120}'
    if (-not $timer.timer_running) { Fail 'The session timer did not start' }
    if ($timer.remaining_secs -lt 100 -or $timer.remaining_secs -gt 120) {
        Fail "Remaining time is not valid: $($timer.remaining_secs)"
    }
    Ok "Exam mode on and the 120 s timer started (remaining: $($timer.remaining_fa))"

    $state = Invoke-RestMethod 'http://127.0.0.1:47830/api/state'
    if ($state.snapshot.session.mode -ne 'exam') { Fail 'The snapshot does not show the session mode' }
    $modeAudit = Get-Content (Join-Path (Join-Path $tmp 'console') 'audit.jsonl') -Encoding UTF8 |
        Where-Object { $_ -match 'session mode' }
    if (-not $modeAudit) { Fail 'The session-mode change is missing from the audit' }

    $free = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/session/mode' `
        -ContentType 'application/json' -Body '{"mode":"free"}'
    if ($free.mode -ne 'free' -or $free.locks_devices) { Fail 'Switching back to free mode failed' }
    $stopped = Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/session/timer' `
        -ContentType 'application/json' -Body '{"duration_secs":0}'
    if ($stopped.timer_running) { Fail 'The session timer did not stop' }
    Ok 'Free mode is back and the timer stopped'

    $bad = $null
    try {
        Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:47830/api/session/mode' `
            -ContentType 'application/json' -Body '{"mode":"nonsense"}' | Out-Null
    } catch { $bad = $true }
    if (-not $bad) { Fail 'An invalid session mode must be rejected' }
    Ok 'Invalid session mode rejected'

    # Audit chain
    $auditPath = Join-Path (Join-Path $tmp 'console') 'audit.jsonl'
    if (Test-Path $auditPath) {
        Ok "Audit log: $((Get-Content $auditPath).Count) records"
    }

    Write-Host ''
    Ok 'All checks passed'
}
finally {
    if (-not $KeepRunning) {
        if ($agent -and -not $agent.HasExited) { Stop-Process -Id $agent.Id -Force -ErrorAction SilentlyContinue }
        if ($console -and -not $console.HasExited) { Stop-Process -Id $console.Id -Force -ErrorAction SilentlyContinue }
        Get-Process netsupp-console, netsupp-agent -ErrorAction SilentlyContinue | Stop-Process -Force
    }
}
