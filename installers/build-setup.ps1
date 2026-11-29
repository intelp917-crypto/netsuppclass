<#
.SYNOPSIS
    ساخت بسته نصب نت‌ساپ کلاس (عامل + کنسول + نصب‌کننده بومی).

.DESCRIPTION
    نسخه release را می‌سازد و در dist\NetSupp-Setup-<version>\ کنار هم می‌گذارد:
    netsupp-setup.exe (نصب‌کننده بومی، بدون PowerShell و بدون پنجره کنسول)،
    netsupp-agent.exe، netsupp-console.exe، netsupp.ico و نشان دانشگاه.
    در پایان یک ZIP و — اگر IExpress در دسترس باشد — یک فایل تک‌فایلی
    NetSuppClassroom-Setup.exe می‌سازد.

.EXAMPLE
    .\installers\build-setup.ps1
    .\installers\build-setup.ps1 -Exe
#>
[CmdletBinding()]
param(
    [switch]$SkipBuild,
    [switch]$Exe
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

if (-not $SkipBuild) {
    Write-Host 'ساخت نسخه release…'
    # A running copy would lock the target\release binary (Access is denied).
    Get-Process netsupp-console, netsupp-agent, netsupp-setup -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
    cargo build --release -p netsupp-console -p netsupp-agent -p netsupp-setup
    if ($LASTEXITCODE -ne 0) { throw 'ساخت release ناموفق بود.' }
}

$version = (Select-String -Path 'Cargo.toml' -Pattern '^\s*version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { $version = '0.0.0' }
$name = "NetSupp-Setup-$version"
$dist = Join-Path $root "dist\$name"
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force -Path $dist | Out-Null

$files = @(
    @{ Source = 'target\release\netsupp-setup.exe'; Name = 'netsupp-setup.exe' },
    @{ Source = 'target\release\netsupp-agent.exe'; Name = 'netsupp-agent.exe' },
    @{ Source = 'target\release\netsupp-console.exe'; Name = 'netsupp-console.exe' },
    @{ Source = 'resources\netsupp.ico'; Name = 'netsupp.ico' },
    @{ Source = 'National_University_of_Skills.png'; Name = 'National_University_of_Skills.png' }
)
foreach ($file in $files) {
    if (-not (Test-Path $file.Source)) { throw "فایل ورودی پیدا نشد: $($file.Source)" }
    Copy-Item $file.Source (Join-Path $dist $file.Name) -Force
}

$guide = @"
نت‌ساپ کلاس — بسته نصب
دانشگاه ملی مهارت

روش نصب
  1) netsupp-setup.exe را اجرا کنید. ویندوز مستقیماً دسترسی مدیر می‌خواهد؛
     هیچ پنجره PowerShell یا cmd باز نمی‌شود.
  2) نقش این رایانه را انتخاب کنید:
       - «استاد»: کنسول مدیریت کلاس.
       - «دانش‌آموز»: کد ثبت شش‌نویسی کلاس را از کنسول استاد بگیرید و وارد کنید.
  3) «نصب» را بزنید.

نصب بی‌صدا (تصویرسازی آزمایشگاه)
  netsupp-setup.exe --role student --code ABC123 --silent
  netsupp-setup.exe --role teacher --silent

حذف
  از «برنامه‌ها و ویژگی‌ها» یا:
  netsupp-setup.exe --uninstall
  netsupp-setup.exe --uninstall --purge --silent

نکته‌ها
  * نقش دانش‌آموز پنجره ندارد؛ فقط یک آیکون در سینی سیستم است.
  * نگهبان سامانه‌ای در صورت بسته‌شدن عامل، آن را دوباره اجرا می‌کند.
  * میان‌برها با نام فارسی درست ساخته می‌شوند (بدون ????).
  * برای قفل کامل ورودی صفحه‌کلید به درایور امضاشده نیاز است (نسخه بعد).
"@
Set-Content -Path (Join-Path $dist 'README-SETUP.txt') -Value $guide -Encoding UTF8
Copy-Item 'README.md' $dist -Force

Get-ChildItem $dist -File | Select-Object Name, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } | Format-Table -AutoSize

$zip = Join-Path $root "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path "$dist\*" -DestinationPath $zip
Write-Host "بسته آماده است: $zip" -ForegroundColor Green

if ($Exe) {
    $iexpress = Get-Command iexpress.exe -ErrorAction SilentlyContinue
    if (-not $iexpress) {
        Write-Warning 'IExpress در این ویندوز پیدا نشد؛ فقط پوشه و ZIP ساخته شد.'
        exit 0
    }
    $target = Join-Path $root 'dist\NetSuppClassroom-Setup.exe'
    if (Test-Path $target) { Remove-Item $target -Force }
    $sed = Join-Path $env:TEMP ("netsupp-{0}.sed" -f [guid]::NewGuid().ToString('N'))
    # AppLaunched is the native installer: IExpress never runs PowerShell or cmd.
    $names = @('netsupp-setup.exe', 'netsupp-agent.exe', 'netsupp-console.exe', 'netsupp.ico', 'National_University_of_Skills.png', 'README-SETUP.txt')
    $strings = for ($i = 0; $i -lt $names.Count; $i++) { "FILE$i=`"$($names[$i])`"" }
    $sources = for ($i = 0; $i -lt $names.Count; $i++) { "%FILE$i%=" }
    $sedText = @"
[Version]
Class=IEXPRESS
SEDVersion=3
[Options]
PackagePurpose=InstallApp
ShowInstallProgramWindow=0
HideExtractAnimation=1
UseLongFileName=1
InsideCompressed=0
CAB_FixedSize=0
CAB_ResvCodeSigning=0
RebootMode=N
InstallPrompt=
DisplayLicense=
FinishMessage=
TargetName=$target
FriendlyName=NetSupp Classroom Setup
AppLaunched=netsupp-setup.exe
PostInstallCmd=<None>
AdminQuietInstCmd=
UserQuietInstCmd=
SourceFiles=SourceFiles
[Strings]
$($strings -join "`r`n")
[SourceFiles]
SourceFiles0=$dist
[SourceFiles0]
$($sources -join "`r`n")
"@
    Set-Content -Path $sed -Value $sedText -Encoding ASCII
    & iexpress.exe /N /Q $sed | Out-Null
    Start-Sleep -Seconds 2
    Remove-Item $sed -Force -ErrorAction SilentlyContinue
    if (Test-Path $target) {
        Write-Host "فایل نصب تک‌فایلی آماده است: $target" -ForegroundColor Green
    } else {
        Write-Warning 'ساخت فایل تک‌فایلی با IExpress ناموفق بود؛ از netsupp-setup.exe داخل پوشه استفاده کنید.'
    }
}
