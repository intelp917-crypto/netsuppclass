# The per-machine install of `tools/msi-machine.sh`: install for every user,
# check the shared places a per-machine install writes to, prove that the
# per-user build refuses to sit next to it, then uninstall and check the
# machine is clean again. Windows Installer needs an administrator for all of
# this, so the script refuses to run without one instead of half-measuring.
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

$machineMsi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version-perMachine.msi"
$userMsi = Join-Path $root "dist\$Version\NetSuppClassroom-$Version-perUser.msi"
foreach ($file in @($machineMsi, $userMsi)) {
    if (-not (Test-Path $file)) { Fail "missing MSI: $file" }
}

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
Write-Host "msi-machine: installing $Version for every user"
$code = Run-Msi "/i `"$machineMsi`" /qn /l*v `"$Work\install.log`""
if ($code -ne 0) { Fail "the per-machine install returned $code, see $Work\install.log" }

foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    $path = Join-Path $installDir $exe
    if (-not (Test-Path $path)) { Fail "the per-machine install left no $exe in Program Files" }
    $info = (Get-Item $path).VersionInfo
    if ([string]$info.FileVersionRaw -ne $Version) { Fail "$exe says file version $($info.FileVersionRaw)" }
    if ($null -eq [System.Drawing.Icon]::ExtractAssociatedIcon($path)) { Fail "$exe has no icon" }
}

$entry = ArpEntry $Version
if (-not $entry) { Fail "the per-machine install registered no $Version entry under HKLM" }

$shellApp = New-Object -ComObject Shell.Application
function Shortcut-Target([string]$Path) {
    $folder = $shellApp.Namespace((Split-Path -Parent $Path))
    $item = $folder.ParseName((Split-Path -Leaf $Path))
    if ($null -eq $item) { return '' }
    return [string]$item.ExtendedProperty('System.Link.TargetParsingPath')
}

$menuLinks = @(Get-ChildItem $menuDir -Filter *.lnk -ErrorAction SilentlyContinue)
if ($menuLinks.Count -lt 2) { Fail "the shared Start Menu folder has $($menuLinks.Count) shortcut(s), expected 2" }
$targets = @($menuLinks | ForEach-Object { Shortcut-Target $_.FullName })
foreach ($exe in @('netsupp.exe', 'netsupp-ui.exe')) {
    if ($targets -notcontains (Join-Path $installDir $exe)) { Fail "no shared Start Menu shortcut starts $exe" }
}
$desktopLink = Get-ChildItem $publicDesktop -Filter *.lnk -ErrorAction SilentlyContinue |
    Where-Object { (Shortcut-Target $_.FullName) -eq (Join-Path $installDir 'netsupp-ui.exe') } |
    Select-Object -First 1
if (-not $desktopLink) { Fail 'the per-machine install left no shortcut on the shared desktop' }
Write-Host 'msi-machine: the programs are in Program Files, the shared Start Menu and the shared desktop have their shortcuts'

$rules = @('NetSupp console control', 'NetSupp console discovery', 'NetSupp agent discovery')
foreach ($rule in $rules) {
    if (-not (Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue)) {
        Fail "the install left no firewall rule '$rule'"
    }
}
$run = Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if (-not $run -or -not $run.NetSuppAgent) { Fail 'the machine install left no login entry for every user' }
Write-Host 'msi-machine: the three firewall rules and the machine-wide login entry are there'

Write-Host 'msi-machine: the per-user build must refuse to sit next to it'
# A folder an earlier run left behind is not evidence about this attempt.
$userInstallDir = Join-Path $env:LOCALAPPDATA 'Programs\NetSupp'
if (Test-Path $userInstallDir) { Remove-Item $userInstallDir -Recurse -Force }
$code = Run-Msi "/i `"$userMsi`" /qn /l*v `"$Work\other-scope.log`""
if ($code -eq 0) {
    $null = Run-Msi "/x `"$userMsi`" /qn"
    Fail 'the per-user install was allowed next to the per-machine one'
}
$log = Get-Content (Join-Path $Work 'other-scope.log') -Raw
if ($log -notmatch 'already installed for the other scope') {
    Fail "the refusal did not explain itself, see $Work\other-scope.log"
}
if (Test-Path $userInstallDir) {
    Fail 'the refused per-user install still wrote into the user profile'
}
Write-Host "msi-machine: the per-user install was refused with the sentence the source carries"

Write-Host 'msi-machine: uninstalling the machine product'
$code = Run-Msi "/x `"$machineMsi`" /qn /l*v `"$Work\uninstall.log`""
if ($code -ne 0) { Fail "the uninstall returned $code, see $Work\uninstall.log" }
if (Test-Path (Join-Path $installDir 'netsupp-ui.exe')) { Fail 'the uninstall left the programs in Program Files' }
if (Test-Path $installDir) {
    # Windows Installer removes its own files and an empty folder; this machine
    # has a 1.x tree under the same name, and removing it is not ours to do.
    Write-Host "msi-machine: note: $installDir still holds files this product did not install (the 1.x tree)"
}
if (Test-Path $menuDir) { Fail 'the uninstall left the shared Start Menu folder behind' }
if (Test-Path $desktopLink.FullName) { Fail 'the uninstall left the shared desktop shortcut behind' }
if (ArpEntry $Version) { Fail 'Apps & features still lists the product' }
foreach ($rule in $rules) {
    if (Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue) {
        Fail "the uninstall left firewall rule '$rule'"
    }
}
$run = Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if ($run -and $run.NetSuppAgent) { Fail 'the uninstall left the machine login entry behind' }
Write-Host 'msi-machine: the uninstall removed the files, the three shortcuts, the folders, the entry, the firewall rules and the login entry'

Write-Host 'msi-machine: FIREWALL=0 and AUTOSTART=0 touch neither the firewall nor the login list'
$code = Run-Msi "/i `"$machineMsi`" /qn FIREWALL=0 AUTOSTART=0 /l*v `"$Work\quiet.log`""
if ($code -ne 0) { Fail "the quiet install returned $code, see $Work\quiet.log" }
foreach ($rule in $rules) {
    if (Get-NetFirewallRule -DisplayName $rule -ErrorAction SilentlyContinue) {
        Fail "FIREWALL=0 still added the rule '$rule'"
    }
}
$run = Get-ItemProperty 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Run' -ErrorAction SilentlyContinue
if ($run -and $run.NetSuppAgent) { Fail 'AUTOSTART=0 still added the machine login entry' }
$code = Run-Msi "/x `"$machineMsi`" /qn"
if ($code -ne 0) { Fail "the uninstall of the quiet install returned $code" }
Write-Host 'msi-machine: the two switches kept the machine as it was'

Write-Host 'msi-machine: ok'
