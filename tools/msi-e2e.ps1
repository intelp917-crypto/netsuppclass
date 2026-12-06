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
$msi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version.msi"
$upgradeMsi = Join-Path $Work "upgrade\NetSuppClassroom-$UpgradeVersion.msi"
foreach ($file in @($msi, $upgradeMsi)) {
    if (-not (Test-Path $file)) { Fail "missing MSI: $file" }
}

function Msi-Column([string]$Path, [string]$Sql) {
    # One column, every row. Reading the record's FieldCount through COM is
    # unreliable, so each caller asks for exactly one column.
    $installer = New-Object -ComObject WindowsInstaller.Installer
    $db = $installer.OpenDatabase($Path, 0)
    $view = $db.OpenView($Sql)
    $view.Execute()
    $values = @()
    while ($row = $view.Fetch()) { $values += $row.StringData(1) }
    $view.Close()
    return $values
}

# The page a person sees when the MSI is double-clicked: one question,
# three answers, and a property that starts unset so Install cannot be
# pressed before a role is picked.
# The RadioButton table behind the role page: a property that starts unset,
# three answers, and a hidden fourth entry that ICE34 needs for that default.
$roleOptions = @(Msi-Column $msi "SELECT Value FROM RadioButton WHERE Property='ROLE'")
foreach ($role in @('teacher', 'student', 'unset')) {
    if ($roleOptions -notcontains $role) { Fail "the role page does not offer $role" }
}
Write-Host 'msi-e2e: the package asks the role on RoleDlg (teacher, student)'

# A previous run may have left the product installed.
$existing = ArpEntry
if ($existing) {
    Write-Host "msi-e2e: removing a previous install $($existing.Key)"
    $null = Run-Msi "/x $($existing.Key) /qn"
}
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'NetSuppAgent' -ErrorAction SilentlyContinue

Write-Host "msi-e2e: installing $Version per user"
$code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1 /l*v `"$Work\install.log`""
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
if ($shortcuts.Count -lt 3) { Fail "the Start Menu folder has $($shortcuts.Count) shortcut(s), expected 3" }

# Each program carries its own icon and its own name, so Explorer, the
# Start Menu and the Properties tab can tell them apart.
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    $path = Join-Path $installDir $exe
    $info = (Get-Item $path).VersionInfo
    if ($info.ProductName -ne 'NetSupp Classroom') { Fail "$exe says product '$($info.ProductName)'" }
    if (-not $info.FileDescription) { Fail "$exe has no file description" }
    if (-not $info.CompanyName) { Fail "$exe has no company name" }
    if ($null -eq [System.Drawing.Icon]::ExtractAssociatedIcon($path)) { Fail "$exe has no icon" }
    # The fourth number is the build, so two builds of 2.4.0 are told apart
    # in the Properties tab and not only in Apps & features.
    if ([string]$info.FileVersionRaw -ne $Version) { Fail "$exe says file version '$($info.FileVersionRaw)', expected $Version" }
}
$agentInfo = (Get-Item (Join-Path $installDir 'netsupp.exe')).VersionInfo
if ([string]$agentInfo.FileVersion -ne $Version) { Fail "the agent's file version string is '$($agentInfo.FileVersion)'" }
$windowInfo = (Get-Item (Join-Path $installDir 'netsupp-ui.exe')).VersionInfo
$semver = (($Version -split '\.')[0..2] -join '.')
if (-not ([string]$windowInfo.FileVersion).StartsWith("$semver+")) {
    Fail "the window's file version string is '$($windowInfo.FileVersion)'; Tauri writes the build as semver metadata"
}
Write-Host "msi-e2e: both programs carry their icon, their name, their company and their build ($Version)"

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
Write-Host 'msi-e2e: three Start Menu shortcuts and one desktop shortcut, each with an icon'

Write-Host "msi-e2e: Apps & features shows $($entry.Version) in $($entry.Hive); the files are under LOCALAPPDATA; three Start Menu shortcuts"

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
$code = Run-Msi "/i `"$upgradeMsi`" /qn MSIINSTALLPERUSER=1 /l*v `"$Work\upgrade.log`""
if ($code -ne 0) { Fail "the upgrade returned $code, see $Work\upgrade.log" }
$after = ArpEntry
if (-not $after) { Fail 'the upgrade left no entry in Apps & features' }
if ($after.Version -ne $UpgradeVersion) { Fail "Apps & features says $($after.Version), expected $UpgradeVersion" }
if ($after.Key -eq $before) { Fail 'the upgrade did not replace the product code' }
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    if (-not (Test-Path (Join-Path $installDir $exe))) { Fail "the upgrade left no $exe" }
}
Write-Host "msi-e2e: the upgrade replaced $before with $($after.Key)"

Write-Host 'msi-e2e: uninstalling with the uninstaller the package ships'
$uninstaller = Join-Path $installDir 'NetSuppUninstall.exe'
if (-not (Test-Path $uninstaller)) { Fail 'the install left no NetSuppUninstall.exe' }
$uninstallLink = $shortcuts | Where-Object { (Shortcut-Target $_.FullName) -match 'NetSuppUninstall[.]exe$' } | Select-Object -First 1
if (-not $uninstallLink) { Fail 'the Start Menu has no uninstall shortcut' }
if ((Shortcut-Target $uninstallLink.FullName) -notmatch 'NetSuppUninstall[.]exe$') { Fail 'the uninstall shortcut does not start the uninstaller' }
$code = (Start-Process -FilePath $uninstaller -ArgumentList '-Quiet' -Wait -PassThru).ExitCode
if ($code -ne 0) { Fail "the uninstaller returned $code" }
if (ArpEntry) { Fail 'Apps & features still lists NetSupp Classroom' }
if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'the uninstall left the window behind' }
if (Test-Path $uninstaller) { Fail 'the uninstall left the uninstaller behind' }
if (Test-Path $desktopLink.FullName) { Fail 'the uninstall left the desktop shortcut behind' }
Write-Host 'msi-e2e: the uninstall removed the files, the shortcuts and the entry'

Write-Host 'msi-e2e: upgrading from the released 2.2.0.13 build'
$previous = Join-Path $root 'dist\2.2.0.13\NetSuppClassroom-2.2.0.13-perUser.msi'
if (Test-Path $previous) {
    $code = Run-Msi "/i `"$previous`" /qn /l*v `"$Work\previous.log`""
    if ($code -ne 0) { Fail "the 2.2.0.13 install returned $code, see $Work\previous.log" }
    $old = ArpEntry
    if (-not $old) { Fail 'the released build registered no entry' }
    if ($old.Version -ne '2.2.0.13') { Fail "the released build says '$($old.Version)' in Apps & features" }
    $code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1 /l*v `"$Work\from-previous.log`""
    if ($code -ne 0) { Fail "the upgrade from 2.2.0.13 returned $code, see $Work\from-previous.log" }
    $now = ArpEntry
    if (-not $now) { Fail 'the upgrade from the released build left no entry' }
    if ($now.Version -ne $Version) { Fail "the upgrade from 2.2.0.13 says $($now.Version), expected $Version" }
    $upgraded = (Get-Item (Join-Path $installDir 'netsupp.exe')).VersionInfo
    if ([string]$upgraded.FileVersionRaw -ne $Version) { Fail "the upgraded agent says $($upgraded.FileVersionRaw)" }
    $code = Run-Msi "/x `"$msi`" /qn"
    if ($code -ne 0) { Fail "the uninstall after the upgrade returned $code" }
    Write-Host "msi-e2e: the 2.2.0.13 install was replaced by $Version and its files were replaced too"
} else {
    Write-Host 'msi-e2e: note: dist\2.2.0.13 is missing, the upgrade from the release is not measured'
}

Write-Host 'msi-e2e: the data folder stays unless REMOVEDATA=1'
$dataDir = Join-Path $Work 'data'
$code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1 /l*v `"$Work\data-install.log`""
if ($code -ne 0) { Fail "the install for the data test returned $code" }
New-Item -ItemType Directory -Force -Path $dataDir | Out-Null
$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $dataDir 'settings.json'), '{}', $utf8)
[IO.File]::WriteAllText((Join-Path $dataDir 'note-for-the-teacher.txt'), 'keep me', $utf8)
$code = Run-Msi "/x `"$msi`" /qn NETSUPP_DATA=`"$dataDir`" /l*v `"$Work\data-keep.log`""
if ($code -ne 0) { Fail "the uninstall of the data test returned $code" }
if (-not (Test-Path (Join-Path $dataDir 'settings.json'))) { Fail 'the uninstall removed the data without being asked' }
Write-Host 'msi-e2e: an uninstall without REMOVEDATA kept the data'

$code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1"
if ($code -ne 0) { Fail "the second install for the data test returned $code" }
$code = Run-Msi "/x `"$msi`" /qn REMOVEDATA=1 NETSUPP_DATA=`"$dataDir`" /l*v `"$Work\data-remove.log`""
if ($code -ne 0) { Fail "the uninstall with REMOVEDATA=1 returned $code, see $Work\data-remove.log" }
if (Test-Path (Join-Path $dataDir 'settings.json')) { Fail 'REMOVEDATA=1 left settings.json behind' }
if (-not (Test-Path (Join-Path $dataDir 'note-for-the-teacher.txt'))) { Fail 'REMOVEDATA=1 removed a file the program did not write' }
Remove-Item $dataDir -Recurse -Force
Write-Host 'msi-e2e: REMOVEDATA=1 emptied the program files and left the note the program did not write'

Write-Host 'msi-e2e: a silent install can set the role and the room'
$provision = Join-Path $Work 'provision'
if (Test-Path $provision) { Remove-Item $provision -Recurse -Force }
$code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1 ROLE=student ROOM=Lab3 NETSUPP_DATA=`"$provision`" /l*v `"$Work\provision.log`""
if ($code -ne 0) { Fail "the provisioning install returned $code, see $Work\provision.log" }
$settingsFile = Join-Path $provision 'settings.json'
if (-not (Test-Path $settingsFile)) { Fail 'the provisioning install wrote no settings.json' }
$settings = Get-Content $settingsFile -Raw | ConvertFrom-Json
if ($settings.role -ne 'student') { Fail "the provisioned role is '$($settings.role)'" }
if ($settings.room -ne 'Lab3') { Fail "the provisioned room is '$($settings.room)'" }
$run = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'a student install still brought the console window' }
$studentLinks = @(Get-ChildItem -Force $shortcutDir -Filter *.lnk -ErrorAction SilentlyContinue)
if ($studentLinks.Count -ne 2) { Fail "a student install left $($studentLinks.Count) Start Menu shortcut(s), expected the agent and the uninstaller" }
if (-not $run -or -not $run.NetSuppAgent) { Fail 'the install left no login entry' }

# The login entry is only as good as the command it holds: it must quote
# the installed path and pass `student`, and that command must really keep
# an agent up. Start it, look at the process, then stop the one we started.
$runCommand = [string]$run.NetSuppAgent
$quoted = '^".+netsupp[.]exe" student$'
if ($runCommand -notmatch $quoted) { Fail "the login entry is not a quoted netsupp.exe student: $runCommand" }
$agentPath = Join-Path $installDir 'netsupp.exe'
if (-not (Test-Path $agentPath)) { Fail 'the login entry points at a missing agent' }
$agent = Start-Process -FilePath $agentPath -ArgumentList 'student' -PassThru
Start-Sleep -Milliseconds 2000
$agent.Refresh()
if ($agent.HasExited) { Fail 'the agent from the login command exited at once' }
Stop-Process -Id $agent.Id -Force
Start-Sleep -Milliseconds 500
Write-Host 'msi-e2e: the login command starts the agent and it stays up until stopped'
if ($run.NetSuppAgent -notmatch 'netsupp\.exe"? student') { Fail "the login entry is '$($run.NetSuppAgent)'" }
$code = Run-Msi "/x `"$msi`" /qn"
if ($code -ne 0) { Fail "the uninstall after provisioning returned $code" }
$run = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if ($run -and $run.NetSuppAgent) { Fail 'the uninstall left the login entry behind' }
Write-Host 'msi-e2e: the role and the room were written; the agent joined the login list and left it'

Write-Host 'msi-e2e: AUTOSTART=0 keeps the agent out of the login list'
$code = Run-Msi "/i `"$msi`" /qn MSIINSTALLPERUSER=1 ROLE=student AUTOSTART=0 NETSUPP_DATA=`"$provision`" /l*v `"$Work\noautostart.log`""
if ($code -ne 0) { Fail "the AUTOSTART=0 install returned $code" }
$run = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if ($run -and $run.NetSuppAgent) { Fail 'AUTOSTART=0 still added the login entry' }
$code = Run-Msi "/x `"$msi`" /qn"
if ($code -ne 0) { Fail "the uninstall of the AUTOSTART=0 build returned $code" }
Write-Host 'msi-e2e: AUTOSTART=0 left the login list alone'

Write-Host 'msi-e2e: the same file refuses a per-machine install without elevation'
$code = Run-Msi "/i `"$msi`" /qn ALLUSERS=1 /l*v `"$Work\machine.log`""
if ($code -eq 0) {
    $null = Run-Msi "/x `"$msi`" /qn"
    Fail 'a per-machine install succeeded without elevation'
}
Write-Host "msi-e2e: the per-machine install was refused with $code, as expected without elevation"

Write-Host 'msi-e2e: ok'
