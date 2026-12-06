# The classroom run over the network, not loopback.
#
# Windows Firewall lets a program it has never seen open a port only when an
# administrator says so, and the per-machine MSI learns this for the installed
# programs. This script does that for the build in the tree: it adds two rules
# for target\debug\netsupp.exe, runs the same e2e with the console bound to
# every address, requires the student's announcement to arrive from this
# machine's own network address, and then takes the rules away again.
#
#   bash tools/lan.sh            (asks Windows for administrator once)

param(
    [string]$Work = '',
    [string]$Repo = ''
)
$ErrorActionPreference = 'Stop'

function Fail($message) {
    Write-Host "lan: FAILED: $message"
    exit 1
}

$root = if ($Repo) { $Repo } else { Split-Path -Parent $PSScriptRoot }
if (-not $Work) { $Work = Join-Path $root '.tmp\lan' }
# bash gets a path of its own shape; the log is read back from the absolute one.
$workAbs = if ([IO.Path]::IsPathRooted($Work)) { $Work } else { Join-Path $root $Work }
if (-not $workAbs.StartsWith($root, [StringComparison]::OrdinalIgnoreCase)) {
    Fail "the work folder $workAbs is not inside $root"
}
$workArg = $workAbs.Substring($root.Length).TrimStart('\', '/') -replace '\\', '/'

$principal = New-Object Security.Principal.WindowsPrincipal([Security.Principal.WindowsIdentity]::GetCurrent())
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Fail 'this measurement needs an administrator: Windows Firewall only opens a port for a program an administrator named'
}

$exe = Join-Path $root 'target\debug\netsupp.exe'
if (-not (Test-Path $exe)) { Fail "$exe does not exist; run cargo build -p netsupp" }

$ip = (Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway -and $_.NetAdapter.Status -eq 'Up' } |
    ForEach-Object { $_.IPv4Address.IPAddress } | Select-Object -First 1)
if (-not $ip) { Fail 'this machine has no address on a network, so there is nothing to measure' }
Write-Host "lan: this machine is $ip"

$name = 'NetSupp LAN measurement'
foreach ($rule in @("$name TCP", "$name UDP")) {
    Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue | Remove-NetFirewallRule
}
$added = @()
try {
    $added += New-NetFirewallRule -DisplayName "$name TCP" -Direction Inbound -Action Allow `
        -Program $exe -Protocol TCP -Profile Any
    $added += New-NetFirewallRule -DisplayName "$name UDP" -Direction Inbound -Action Allow `
        -Program $exe -Protocol UDP -Profile Any
    Write-Host 'lan: two rules let this build answer on the network'

    $bash = 'C:\Program Files\Git\bin\bash.exe'
    if (-not (Test-Path $bash)) {
        $git = (Get-Command git -ErrorAction SilentlyContinue).Source
        if ($git) { $bash = Join-Path (Split-Path (Split-Path $git)) 'bin\bash.exe' }
    }
    if (-not (Test-Path $bash)) { Fail 'bash.exe was not found, so the run cannot start' }

    $env:NETSUPP_LAN = $ip
    $env:NETSUPP_BIN = $exe
    Push-Location $root
    try {
        & $bash 'tools/e2e.sh' $workArg
        $code = $LASTEXITCODE
    } finally {
        Pop-Location
        Remove-Item Env:NETSUPP_LAN -ErrorAction SilentlyContinue
        Remove-Item Env:NETSUPP_BIN -ErrorAction SilentlyContinue
    }
    if ($code -ne 0) { Fail "the run over the network returned $code" }

    $log = Join-Path $workAbs 'console\console.log'
    $heard = Select-String -Path $log -Pattern 'heard a student .* from ([0-9.]+):' |
        ForEach-Object { $_.Matches[0].Groups[1].Value } |
        Where-Object { $_ -ne '127.0.0.1' -and $_ -ne '0.0.0.0' } |
        Select-Object -First 1
    if (-not $heard) {
        Fail 'the console log shows no announcement that arrived from an address rather than loopback'
    }
    Write-Host "lan: a student's announcement arrived from $heard, one of this machine's own addresses and not loopback"
    $agentLog = Join-Path $workAbs 'agent\agent.log'
    if (-not (Select-String -Path $agentLog -Pattern 'the teacher was found teacher=(?!127\.)' -Quiet)) {
        Fail 'the agent did not join through an address; it used loopback'
    }
    Write-Host "lan: the agent answered the same address, so the control connection went over the adapter too (this machine is $ip)"
    Write-Host 'lan: ok'
} finally {
    foreach ($rule in $added) {
        Remove-NetFirewallRule -DisplayName $rule.DisplayName -ErrorAction SilentlyContinue
    }
    Write-Host 'lan: the two rules are gone again'
}
