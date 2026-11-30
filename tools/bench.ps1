<#
.SYNOPSIS
    Sample resource use of the NetSupp console and agent.

.DESCRIPTION
    For each process it samples working set, private bytes, thread/handle counts and CPU percent
    at equal intervals, then prints a summary and writes a CSV.

.PARAMETER Seconds
    Total measurement window (default 30 s).

.PARAMETER Interval
    Sample interval (default 5 s).

.EXAMPLE
    .\tools\bench.ps1 -Seconds 60
#>
[CmdletBinding()]
param(
    [int]$Seconds = 30,
    [int]$Interval = 5
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
$csv = Join-Path $root '.tmp\bench.csv'
New-Item -ItemType Directory -Force (Split-Path $csv) | Out-Null

$names = @('netsupp-console', 'netsupp-agent')
$cores = [Environment]::ProcessorCount
$samples = @()
$previous = @{}

foreach ($name in $names) {
    $p = Get-Process $name -ErrorAction SilentlyContinue
    if ($p) { $previous[$name] = @{ cpu = $p.CPU; ts = Get-Date } }
}

$elapsed = 0
while ($elapsed -lt $Seconds) {
    Start-Sleep -Seconds $Interval
    $elapsed += $Interval
    $now = Get-Date
    foreach ($name in $names) {
        $p = Get-Process $name -ErrorAction SilentlyContinue
        if (-not $p) { continue }
        $cpuPct = 0.0
        if ($previous.ContainsKey($name)) {
            $dt = ($now - $previous[$name].ts).TotalSeconds
            if ($dt -gt 0) { $cpuPct = [math]::Round((($p.CPU - $previous[$name].cpu) / $dt) * 100 / $cores, 2) }
        }
        $previous[$name] = @{ cpu = $p.CPU; ts = $now }
        $samples += [pscustomobject]@{
            t_s         = $elapsed
            process     = $name
            working_set = [math]::Round($p.WorkingSet64 / 1MB, 1)
            private_mb  = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
            threads     = $p.Threads.Count
            handles     = $p.Handles
            cpu_pct     = $cpuPct
        }
    }
}

$samples | Export-Csv -Path $csv -NoTypeInformation -Encoding utf8

$samples | Group-Object process | ForEach-Object {
    $g = $_.Group
    [pscustomobject]@{
        process        = $_.Name
        samples        = $g.Count
        ws_mb_avg      = [math]::Round(($g | Measure-Object working_set -Average).Average, 1)
        ws_mb_max      = ($g | Measure-Object working_set -Maximum).Maximum
        private_mb_avg = [math]::Round(($g | Measure-Object private_mb -Average).Average, 1)
        cpu_pct_avg    = [math]::Round(($g | Measure-Object cpu_pct -Average).Average, 2)
        cpu_pct_max    = ($g | Measure-Object cpu_pct -Maximum).Maximum
        threads_max    = ($g | Measure-Object threads -Maximum).Maximum
        handles_max    = ($g | Measure-Object handles -Maximum).Maximum
    }
} | Format-Table -AutoSize

Write-Host "Cores: $cores  |  CSV: $csv"
Write-Host 'Note: debug numbers are not comparable with release; state the build in the report.'
