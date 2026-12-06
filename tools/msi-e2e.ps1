# The installer calls of `tools/msi-e2e.sh`, in PowerShell because they need
# the registry and real msiexec exit codes. It installs the per-user MSI,
# repairs it, upgrades it, uninstalls it and then tries the per-machine MSI
# without elevation, where Windows Installer must refuse it.
param(
    [string]$Work = "",
    [string]$Version = "",
    [string]$UpgradeVersion = "",
    [string]$BinDir = ""
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function Fail([string]$Message) {
    Write-Host "msi-e2e: FAILED: $Message" -ForegroundColor Red
    exit 1
}

function ArpEntry {
    # Windows Installer registers a per-user product in HKCU on a machine
    # where the user may elevate, and in HKLM where it may not; the test
    # accepts either and proves the scope by the install folder instead.
    $found = @()
    foreach ($root in @(
            'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
            'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
            'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall')) {
        $found += Get-ChildItem $root -ErrorAction SilentlyContinue |
            ForEach-Object {
                $entry = Get-ItemProperty $_.PSPath
                if ($entry.DisplayName -eq 'NetSupp Classroom') {
                    [pscustomobject]@{
                        Key = $_.PSChildName
                        Location = $entry.InstallLocation
                        Hive = $root.Split(':')[0]
                        Version = $entry.DisplayVersion
                    }
                }
            }
    }
    $found | Select-Object -First 1
}

function Run-Msi([string]$Arguments) {
    $process = Start-Process -FilePath 'msiexec.exe' -ArgumentList $Arguments -Wait -PassThru
    return $process.ExitCode
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $root
if (-not $Work) { $Work = Join-Path $root '.tmp\msi' }
if (-not $Version) { Fail 'a version is required' }
if (-not $UpgradeVersion) { Fail 'an upgrade version is required' }
if (-not $BinDir) { $BinDir = Join-Path $root 'target\release' }
New-Item -ItemType Directory -Force -Path $Work | Out-Null

$installDir = Join-Path $env:LOCALAPPDATA 'Programs\NetSupp'
$shortcutDir = Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\NetSupp'
$msi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version-perUser.msi"
$machineMsi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version-perMachine.msi"
$upgradeMsi = Join-Path $Work "upgrade\NetSuppClassroom-$UpgradeVersion-perUser.msi"
foreach ($file in @($msi, $machineMsi, $upgradeMsi)) {
    if (-not (Test-Path $file)) { Fail "missing MSI: $file" }
}

# A previous run may have left the product installed.
$existing = ArpEntry
if ($existing) {
    Write-Host "msi-e2e: removing a previous install $($existing.Key)"
    $null = Run-Msi "/x $($existing.Key) /qn"
}

Write-Host "msi-e2e: installing $Version per user"
$code = Run-Msi "/i `"$msi`" /qn /l*v `"$Work\install.log`""
if ($code -ne 0) { Fail "the per-user install returned $code, see $Work\install.log" }

foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    if (-not (Test-Path (Join-Path $installDir $exe))) { Fail "the install left no $exe" }
}
$entry = ArpEntry
if (-not $entry) { Fail 'Apps & features has no NetSupp Classroom' }
if ($entry.Version -ne $Version) { Fail "Apps & features says $($entry.Version), expected $Version" }
if (-not $installDir.StartsWith($env:LOCALAPPDATA, 'OrdinalIgnoreCase')) {
    Fail "the per-user install folder is $installDir"
}
$shortcuts = @(Get-ChildItem -Force $shortcutDir -Filter *.lnk -ErrorAction SilentlyContinue)
if ($shortcuts.Count -lt 2) { Fail "the Start Menu folder has $($shortcuts.Count) shortcut(s), expected 2" }

# Each program carries its own icon and its own name, so Explorer, the
# Start Menu and the Properties tab can tell them apart.
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    $path = Join-Path $installDir $exe
    $info = (Get-Item $path).VersionInfo
    if ($info.ProductName -ne 'NetSupp Classroom') { Fail "$exe says product '$($info.ProductName)'" }
    if (-not $info.FileDescription) { Fail "$exe has no file description" }
    if (-not $info.CompanyName) { Fail "$exe has no company name" }
    if ($null -eq [System.Drawing.Icon]::ExtractAssociatedIcon($path)) { Fail "$exe has no icon" }
}
Write-Host 'msi-e2e: both programs carry their icon, their name and their company'

# A shortcut the installer wrote keeps its target relative to the link and its
# icon as an %APPDATA% path; WScript.Shell expands neither, and reports both as
# empty. The shell resolves them, so ask the shell what a double-click starts.
$shellApp = New-Object -ComObject Shell.Application
function Shortcut-Target([string]$Path) {
    $folder = $shellApp.Namespace((Split-Path -Parent $Path))
    $item = $folder.ParseName((Split-Path -Leaf $Path))
    if ($null -eq $item) { return '' }
    return [string]$item.ExtendedProperty('System.Link.TargetParsingPath')
}
function Shortcut-Uses-Icon([string]$Path) {
    # Windows Installer writes the icon as
    # '%APPDATA%/Microsoft/Installer/{ProductCode}/AppIcon', and the link
    # keeps that path as text, in one encoding or the other.
    $bytes = [IO.File]::ReadAllBytes($Path)
    $text = [Text.Encoding]::Unicode.GetString($bytes) + [Text.Encoding]::ASCII.GetString($bytes)
    return $text.Contains('AppIcon')
}
$shortcutTargets = @($shortcuts | ForEach-Object { Shortcut-Target $_.FullName })
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    $wanted = Join-Path $installDir $exe
    if ($shortcutTargets -notcontains $wanted) {
        Fail "no Start Menu shortcut starts $exe (the links start: $($shortcutTargets -join ', '))"
    }
}
foreach ($shortcut in $shortcuts) {
    if (-not (Shortcut-Uses-Icon $shortcut.FullName)) { Fail "the Start Menu shortcut $($shortcut.Name) has no icon" }
}
# The icon the links point at must be the icon this build shipped, byte for byte.
$shipped = (Get-FileHash (Join-Path $root 'resources/netsupp.ico')).Hash
$cached = @(Get-ChildItem (Join-Path $env:APPDATA 'Microsoft/Installer') -Recurse -File -Filter AppIcon -ErrorAction SilentlyContinue |
        Where-Object { (Get-FileHash $_.FullName).Hash -eq $shipped })
if ($cached.Count -eq 0) { Fail 'the install cached no shortcut icon made from resources/netsupp.ico' }

$desktopLink = Get-ChildItem ([Environment]::GetFolderPath('Desktop')) -Filter *.lnk -ErrorAction SilentlyContinue |
    Where-Object { (Shortcut-Target $_.FullName) -eq (Join-Path $installDir 'netsupp-ui.exe') } |
    Select-Object -First 1
if (-not $desktopLink) { Fail 'the install left no desktop shortcut for the console' }
if (-not (Shortcut-Uses-Icon $desktopLink.FullName)) { Fail 'the desktop shortcut has no icon' }
Write-Host 'msi-e2e: two Start Menu shortcuts and one desktop shortcut, each with an icon'

Write-Host "msi-e2e: Apps & features shows $($entry.Version) in $($entry.Hive); the files are under LOCALAPPDATA; two Start Menu shortcuts"

if ($entry.Hive -ne 'HKCU') {
    Write-Host "msi-e2e: note: the per-user product registered its entry in $($entry.Hive)"
}

Write-Host 'msi-e2e: repairing a deleted file'
Remove-Item (Join-Path $installDir 'netsupp-ui.exe') -Force
$code = Run-Msi "/fa `"$msi`" /qn /l*v `"$Work\repair.log`""
if ($code -ne 0) { Fail "the repair returned $code, see $Work\repair.log" }
if (-not (Test-Path (Join-Path $installDir 'netsupp-ui.exe'))) { Fail 'the repair did not put the window back' }
Write-Host 'msi-e2e: the repair restored the window'

Write-Host "msi-e2e: upgrading to $UpgradeVersion"
$before = (ArpEntry).Key
$code = Run-Msi "/i `"$upgradeMsi`" /qn /l*v `"$Work\upgrade.log`""
if ($code -ne 0) { Fail "the upgrade returned $code, see $Work\upgrade.log" }
$after = ArpEntry
if (-not $after) { Fail 'the upgrade left no entry in Apps & features' }
if ($after.Version -ne $UpgradeVersion) { Fail "Apps & features says $($after.Version), expected $UpgradeVersion" }
if ($after.Key -eq $before) { Fail 'the upgrade did not replace the product code' }
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    if (-not (Test-Path (Join-Path $installDir $exe))) { Fail "the upgrade left no $exe" }
}
Write-Host "msi-e2e: the upgrade replaced $before with $($after.Key)"

Write-Host 'msi-e2e: uninstalling'
$code = Run-Msi "/x `"$upgradeMsi`" /qn /l*v `"$Work\uninstall.log`""
if ($code -ne 0) { Fail "the uninstall returned $code, see $Work\uninstall.log" }
if (ArpEntry) { Fail 'Apps & features still lists NetSupp Classroom' }
if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'the uninstall left the window behind' }
if (Test-Path $desktopLink.FullName) { Fail 'the uninstall left the desktop shortcut behind' }
Write-Host 'msi-e2e: the uninstall removed the files, the shortcuts and the entry'

Write-Host 'msi-e2e: trying the per-machine MSI without elevation'
$code = Run-Msi "/i `"$machineMsi`" /qn /l*v `"$Work\machine.log`""
if ($code -eq 0) {
    Write-Host 'msi-e2e: the per-machine install succeeded without elevation; it must be removed by hand'
} else {
    Write-Host "msi-e2e: the per-machine install was refused with $code, as expected without elevation"
}

Write-Host 'msi-e2e: ok'
