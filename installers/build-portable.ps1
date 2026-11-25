<#
.SYNOPSIS
    ساخت بسته پرتابل نت‌ساپ (کنسول + عامل + مستندات).

.DESCRIPTION
    نسخه release را می‌سازد و باینری‌ها را همراه مستندات و اسکریپت نصب در
    dist/NetSupp-<version>/ کپی می‌کند و یک فایل ZIP می‌سازد.

.EXAMPLE
    .\build-portable.ps1
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    Write-Host 'ساخت نسخه release…'
    cargo build --release -p netsupp-console -p netsupp-agent
    if ($LASTEXITCODE -ne 0) { throw 'ساخت ناموفق بود.' }
}

$version = (Select-String -Path 'Cargo.toml' -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { $version = '0.0.0' }
$name = "NetSupp-$version"
$dist = Join-Path $root "dist\$name"

if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force -Path $dist | Out-Null

Copy-Item 'target\release\netsupp-console.exe' $dist
Copy-Item 'target\release\netsupp-agent.exe' $dist
Copy-Item 'installers\install-agent.ps1' $dist
Copy-Item 'README.md' $dist
Copy-Item 'docs' (Join-Path $dist 'docs') -Recurse

Get-ChildItem $dist -Recurse -File |
    Select-Object Name, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } |
    Format-Table -AutoSize

$zip = Join-Path $root "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path "$dist\*" -DestinationPath $zip
Write-Host "بسته آماده است: $zip" -ForegroundColor Green
