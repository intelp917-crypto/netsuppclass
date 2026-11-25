<#
.SYNOPSIS
    استقرار بی‌صدای عامل NetSupp روی یک رایانه ویندوزی.

.DESCRIPTION
    فایل اجرایی را به پوشه نصب کپی می‌کند، عامل را با کد ثبت، ثبت می‌کند، به‌عنوان
    سرویس نصب می‌کند و قواعد فایروال لازم را می‌سازد. برای اجرا به دسترسی مدیر نیاز دارد.

    ⚠️ سرویس در نشست ۰ ضبط صفحه ندارد؛ برای پایش تصویری، عامل باید در نشست کاربر
    اجرا شود (محدودیت مستندشده، فاز ۹).

.PARAMETER Code
    کد ثبت شش‌رقمی از کنسول استاد.

.PARAMETER Source
    مسیر netsupp-agent.exe (پیش‌فرض: کنار همین اسکریپت).

.PARAMETER InstallDir
    پوشه نصب (پیش‌فرض: %ProgramFiles%\NetSupp).

.PARAMETER NoFirewall
    قواعد فایروال ساخته نشوند.

.EXAMPLE
    .\install-agent.ps1 -Code 66CSW0
#>
[CmdletBinding()]
param(
    [Parameter(Mandatory = $true)][string]$Code,
    [string]$Source = (Join-Path $PSScriptRoot 'netsupp-agent.exe'),
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'NetSupp'),
    [switch]$NoFirewall
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

function Assert-Admin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'این اسکریپت باید با دسترسی مدیر اجرا شود.'
    }
}
Assert-Admin

if (-not (Test-Path $Source)) { throw "فایل عامل پیدا نشد: $Source" }
if ($Code -notmatch '^[0-9A-Z]{6}$') { throw "کد ثبت نامعتبر است: $Code" }

if (-not (Test-Path $InstallDir)) { New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null }
$target = Join-Path $InstallDir 'netsupp-agent.exe'

if (Get-Service -Name 'NetSuppAgent' -ErrorAction SilentlyContinue) {
    Write-Host 'سرویس موجود است؛ ابتدا حذف می‌شود.' -ForegroundColor Yellow
    & $target uninstall-service
    Start-Sleep -Seconds 1
}

Copy-Item $Source $target -Force
Write-Host "عامل کپی شد: $target"

& $target install-service --code $Code
if ($LASTEXITCODE -ne 0) { throw 'نصب سرویس ناموفق بود.' }

if (-not $NoFirewall) {
    if (-not (Get-NetFirewallRule -DisplayName 'NetSupp Agent' -ErrorAction SilentlyContinue)) {
        New-NetFirewallRule -DisplayName 'NetSupp Agent' -Direction Inbound -Protocol UDP `
            -LocalPort 47823 -Action Allow -Profile Domain,Private | Out-Null
    }
    if (-not (Get-NetFirewallRule -DisplayName 'NetSupp Session' -ErrorAction SilentlyContinue)) {
        New-NetFirewallRule -DisplayName 'NetSupp Session' -Direction Inbound -Protocol TCP `
            -LocalPort 47824 -Action Allow -Profile Domain,Private | Out-Null
    }
    Write-Host 'قواعد فایروال ساخته شد (پروفایل دامنه/خصوصی).'
}

$svc = Get-Service -Name 'NetSuppAgent'
Write-Host "وضعیت سرویس: $($svc.Status)" -ForegroundColor Green
Write-Host 'یادآوری: دستگاه باید در کنسول استاد تأیید شود تا پایش آغاز شود.'
