<#
.SYNOPSIS
    استقرار بی‌صدای عامل دانش‌آموز (پوشش نازک روی setup.ps1).

.DESCRIPTION
    این اسکریپت برای سازگاری با دستورهای قبلی نگه داشته شده است و همان نصب
    «دانش‌آموز» را انجام می‌دهد: عامل پس‌زمینه در سینی سیستم، نگهبان سامانه‌ای،
    شروع خودکار با ویندوز و قاعده‌های فایروال.

    برای انتخاب نقش با رابط گرافیکی از setup.ps1 بدون پارامتر استفاده کنید.

.EXAMPLE
    .\install-agent.ps1 -Code 66CSW0
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Code,
    [string]$DeviceName = '',
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'NetSupp')
)

$ErrorActionPreference = 'Stop'
$setup = Join-Path $PSScriptRoot 'setup.ps1'
if (-not (Test-Path $setup)) { throw "فایل setup.ps1 پیدا نشد: $setup" }

& $setup -Role Student -Code $Code -DeviceName $DeviceName -InstallDir $InstallDir -Silent
exit $LASTEXITCODE
