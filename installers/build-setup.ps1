<#
.SYNOPSIS
    Build the NetSupp Classroom install package (agent + console + native installer).

.DESCRIPTION
    Builds the release and lays it out in dist\NetSupp-Setup-<version>:
    netsupp-setup.exe (native installer, no PowerShell, no console window),
    netsupp-agent.exe, netsupp-console.exe, netsupp.ico and the institute mark.
    Finally a ZIP and — when IExpress is available — a single-file
    NetSuppClassroom-Setup.exe.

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
    Write-Host 'Building the release…'
    # A running copy would lock the target\release binary (Access is denied).
    Get-Process netsupp-console, netsupp-agent, netsupp-setup -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
    cargo build --release -p netsupp-console -p netsupp-agent -p netsupp-setup
    if ($LASTEXITCODE -ne 0) { throw 'The release build failed.' }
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
    if (-not (Test-Path $file.Source)) { throw "Input file not found: $($file.Source)" }
    Copy-Item $file.Source (Join-Path $dist $file.Name) -Force
}

$guide = @"
NetSupp Classroom — install package
National University of Skills

How to install
  1) Run netsupp-setup.exe. Windows asks for administrator rights directly;
     no PowerShell or cmd window opens.
  2) Choose what this computer does:
       - Teacher: the class console.
       - Student: get the six-character class code from the teacher console and type it in.
  3) Press Install.

Silent install (lab imaging)
  netsupp-setup.exe --role student --code ABC123 --silent
  netsupp-setup.exe --role teacher --silent

Uninstall
  From Apps & features, or:
  netsupp-setup.exe --uninstall
  netsupp-setup.exe --uninstall --purge --silent

Notes
  * The student role has no window; it is one icon in the system tray.
  * The system watchdog restarts the agent if it is closed.
  * Shortcuts get the real product name (no ????).
  * Fully blocking keyboard input needs a signed driver (next release).
"@
Set-Content -Path (Join-Path $dist 'README-SETUP.txt') -Value $guide -Encoding UTF8
Copy-Item 'README.md' $dist -Force

Get-ChildItem $dist -File | Select-Object Name, @{n = 'MB'; e = { [math]::Round($_.Length / 1MB, 2) } } | Format-Table -AutoSize

$zip = Join-Path $root "dist\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path "$dist\*" -DestinationPath $zip
Write-Host "Package ready: $zip" -ForegroundColor Green

if ($Exe) {
    $iexpress = Get-Command iexpress.exe -ErrorAction SilentlyContinue
    if (-not $iexpress) {
        Write-Warning 'IExpress was not found on this Windows; only the folder and ZIP were built.'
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
        Write-Host "Single-file installer ready: $target" -ForegroundColor Green
    } else {
        Write-Warning 'IExpress failed to build the single file; use netsupp-setup.exe from the folder.'
    }
}
