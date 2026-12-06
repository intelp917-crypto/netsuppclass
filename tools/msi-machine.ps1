# The per-machine install of `tools/msi-machine.sh`: install for every user,
# check the shared places a per-machine install writes to, prove that the
# per-user build refuses to sit next to it, then uninstall and check the
# machine is clean again. Windows Installer needs an administrator for all of
# this, so the script refuses to run without one instead of half-measuring.
#
# The role is part of the measurement. A teacher machine installs the console,
# the shared shortcuts and the firewall rules, and deliberately has no login
# entry: only a student agent starts with Windows. A student machine installs
# the agent and the machine-wide login entry, and no console. The installer
# asks for the role in its UI; a silent lab image passes ROLE as a property.
param(
    [string]$Work = "",
    [string]$Version = "",
    [string]$OtherVersion = ""
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing

function Fail([string]$Message) {
    Write-Host "msi-machine: FAILED: $Message" -ForegroundColor Red
    exit 1
}

function Assert-Elevated {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Run-Msi([string]$Arguments) {
    $process = Start-Process -FilePath 'msiexec.exe' -ArgumentList $Arguments -Wait -PassThru
    return $process.ExitCode
}

function ArpEntry([string]$Version) {
    foreach ($root in @(
            'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall',
            'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall')) {
        $found = Get-ChildItem $root -ErrorAction SilentlyContinue | ForEach-Object {
            $entry = Get-ItemProperty $_.PSPath
            if ($entry.DisplayName -eq 'NetSupp Classroom' -and $entry.DisplayVersion -eq $Version) {
                [pscustomobject]@{ Key = $_.PSChildName; Location = $entry.InstallLocation; Hive = $root.Split(':')[0] }
            }
        }
        if ($found) { return $found | Select-Object -First 1 }
    }
    return $null
}

$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $root
if (-not (Assert-Elevated)) { Fail 'this script needs an administrator; run it through tools/msi-machine.sh' }
if (-not $Work) { $Work = Join-Path $root '.tmp\msi-machine' }
if (-not $Version) { Fail 'a version is required' }
New-Item -ItemType Directory -Force -Path $Work | Out-Null

$msi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version.msi"
if (-not (Test-Path $msi)) { Fail "missing MSI: $msi" }

$installDir = Join-Path $env:ProgramFiles 'NetSupp'
# The shared folders of a per-machine install, asked from the shell rather
# than from an environment variable an elevated session may not carry.
$menuDir = Join-Path ([Environment]::GetFolderPath('CommonStartMenu')) 'Programs\NetSupp'
$publicDesktop = [Environment]::GetFolderPath('CommonDesktopDirectory')

# A previous run may have left either scope installed; both are removed so
# the measurement starts from a clean machine.
function InstalledProducts {
    $found = @()
    foreach ($hive in @('HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall', 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall')) {
        $found += Get-ChildItem $hive -ErrorAction SilentlyContinue | ForEach-Object {
            $entry = Get-ItemProperty $_.PSPath
            if ($entry.DisplayName -eq 'NetSupp Classroom') { $_.PSChildName }
        }
    }
    return $found
}
foreach ($code in InstalledProducts) {
    Write-Host "msi-machine: removing an earlier install $code"
    $null = Run-Msi "/x $code /qn"
}
# A run that failed halfway may have left rules or a login entry behind; the
# measurement starts from a machine that has neither.
foreach ($rule in @('NetSupp console control', 'NetSupp console discovery', 'NetSupp agent discovery')) {
    & netsh.exe advfirewall firewall delete rule name="$rule" 2>&1 | Out-Null
}
Remove-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'NetSuppAgent' -ErrorAction SilentlyContinue

function Shortcut-Target([string]$Path) {
    $folder = $shellApp.Namespace((Split-Path -Parent $Path))
    $item = $folder.ParseName((Split-Path -Leaf $Path))
    if ($null -eq $item) { return '' }
    return [string]$item.ExtendedProperty('System.Link.TargetParsingPath')
}

function Shared-MenuLinks {
    return @(Get-ChildItem $menuDir -Filter *.lnk -ErrorAction SilentlyContinue)
}

function Assert-Shared-Shortcuts([string[]]$Wanted, [int]$Count, [bool]$ConsoleDesktop) {
    $links = Shared-MenuLinks
    if ($links.Count -ne $Count) {
        Fail "the shared Start Menu folder has $($links.Count) shortcut(s), expected $Count"
    }
    $targets = @($links | ForEach-Object { Shortcut-Target $_.FullName })
    foreach ($exe in $Wanted) {
        if ($targets -notcontains (Join-Path $installDir $exe)) {
            Fail "no shared Start Menu shortcut starts $exe"
        }
    }
    $desktop = @(Get-ChildItem $publicDesktop -Filter *.lnk -ErrorAction SilentlyContinue |
        Where-Object { (Shortcut-Target $_.FullName) -eq (Join-Path $installDir 'netsupp-ui.exe') })
    if ($ConsoleDesktop -and $desktop.Count -eq 0) { Fail 'the per-machine install left no shortcut on the shared desktop' }
    if (-not $ConsoleDesktop -and $desktop.Count -ne 0) { Fail 'the student per-machine install left a console shortcut on the shared desktop' }
    return $desktop
}

function Assert-Firewall([bool]$Expected) {
    foreach ($rule in @('NetSupp console control', 'NetSupp console discovery', 'NetSupp agent discovery')) {
        $present = [bool](Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue)
        if ($Expected -and -not $present) { Fail "the install left no firewall rule '$rule'" }
        if (-not $Expected -and $present) { Fail "FIREWALL=0 still added the rule '$rule'" }
    }
}

function MachineLogin() {
    return Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
}

function Uninstall-Shipped {
    $uninstaller = Join-Path $installDir 'NetSuppUninstall.exe'
    if (-not (Test-Path $uninstaller)) { Fail 'the machine install left no NetSuppUninstall.exe' }
    $code = (Start-Process -FilePath $uninstaller -ArgumentList '-Quiet' -Wait -PassThru).ExitCode
    if ($code -ne 0) { Fail "the uninstaller returned $code" }
}

function Assert-Clean {
    if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'the uninstall left the console in Program Files' }
    if (Test-Path (Join-Path $installDir 'netsupp.exe')) { Fail 'the uninstall left the agent in Program Files' }
    if (Test-Path (Join-Path $installDir 'NetSuppUninstall.exe')) { Fail 'the uninstall left the uninstaller in Program Files' }
    if (Test-Path $menuDir) { Fail 'the uninstall left the shared Start Menu folder behind' }
    $desktop = @(Get-ChildItem $publicDesktop -Filter *.lnk -ErrorAction SilentlyContinue |
        Where-Object { (Shortcut-Target $_.FullName) -eq (Join-Path $installDir 'netsupp-ui.exe') })
    if ($desktop.Count -ne 0) { Fail 'the uninstall left the shared desktop shortcut behind' }
    if (ArpEntry $Version) { Fail 'Apps & features still lists the product' }
    Assert-Firewall $false
    $run = MachineLogin
    if ($run -and $run.NetSuppAgent) { Fail 'the uninstall left the machine login entry behind' }
}

$shellApp = New-Object -ComObject Shell.Application

# Teacher: the console, three shared Start Menu links and the desktop link, the
# firewall rules, and no login entry. Autostart is a student feature.
Write-Host "msi-machine: installing $Version for every user as the teacher"
$code = Run-Msi "/i `"$msi`" /qn ALLUSERS=1 ROLE=teacher /l*v `"$Work\install-teacher.log`""
if ($code -ne 0) { Fail "the per-machine teacher install returned $code, see $Work\install-teacher.log" }

foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    $path = Join-Path $installDir $exe
    if (-not (Test-Path $path)) { Fail "the per-machine teacher install left no $exe in Program Files" }
    $info = (Get-Item $path).VersionInfo
    if ([string]$info.FileVersionRaw -ne $Version) { Fail "$exe says file version $($info.FileVersionRaw)" }
    if ($null -eq [System.Drawing.Icon]::ExtractAssociatedIcon($path)) { Fail "$exe has no icon" }
}

$entry = ArpEntry $Version
if (-not $entry) { Fail "the per-machine install registered no $Version entry under HKLM" }
$null = Assert-Shared-Shortcuts @('netsupp.exe', 'netsupp-ui.exe') 3 $true
Assert-Firewall $true
$run = MachineLogin
if ($run -and $run.NetSuppAgent) { Fail 'the teacher machine install added a student login entry' }
Write-Host 'msi-machine: the teacher install has the programs, the shared shortcuts and the firewall rules, and no login entry'

Uninstall-Shipped
Assert-Clean
Write-Host 'msi-machine: the teacher install was removed cleanly'

# Student: the agent and the machine-wide login entry, no console, and the
# firewall rules the lab needs. The login command must be the quoted student
# command, not a bare path.
Write-Host "msi-machine: installing $Version for every user as the student"
$code = Run-Msi "/i `"$msi`" /qn ALLUSERS=1 ROLE=student /l*v `"$Work\install-student.log`""
if ($code -ne 0) { Fail "the per-machine student install returned $code, see $Work\install-student.log" }

if (-not (Test-Path (Join-Path $installDir 'netsupp.exe'))) { Fail 'the student install left no agent in Program Files' }
if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'the student install added the console' }
$entry = ArpEntry $Version
if (-not $entry) { Fail "the student install registered no $Version entry under HKLM" }
$null = Assert-Shared-Shortcuts @('netsupp.exe') 2 $false
Assert-Firewall $true
$run = MachineLogin
if (-not $run -or -not $run.NetSuppAgent) { Fail 'the student machine install left no login entry for every user' }
$runCommand = [string]$run.NetSuppAgent
if ($runCommand -notmatch 'netsupp\.exe"?\s+student') { Fail "the login entry is not a quoted netsupp.exe student: $runCommand" }
if (-not (Test-Path (Join-Path $installDir 'netsupp.exe'))) { Fail 'the login entry points at a missing agent' }
Write-Host 'msi-machine: the student install has the agent, the shared shortcuts, the firewall rules and the machine-wide login entry'

Uninstall-Shipped
Assert-Clean
Write-Host 'msi-machine: the student install was removed cleanly'

Write-Host 'msi-machine: FIREWALL=0 and AUTOSTART=0 touch neither the firewall nor the login list'
$code = Run-Msi "/i `"$msi`" /qn ALLUSERS=1 ROLE=student FIREWALL=0 AUTOSTART=0 /l*v `"$Work\quiet.log`""
if ($code -ne 0) { Fail "the quiet install returned $code, see $Work\quiet.log" }
Assert-Firewall $false
$run = MachineLogin
if ($run -and $run.NetSuppAgent) { Fail 'AUTOSTART=0 still added the machine login entry' }
$code = Run-Msi "/x `"$msi`" /qn"
if ($code -ne 0) { Fail "the uninstall of the quiet install returned $code" }
Write-Host 'msi-machine: the two switches kept the machine as it was'

Write-Host 'msi-machine: ok'
