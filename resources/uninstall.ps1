# The uninstaller that ships beside the programs: it finds the product that is
# installed (per user or per machine), asks Windows for the rights a machine
# install needs, and lets msiexec remove it. `-Quiet` is for tools and tests:
# no window, no questions, and a non-zero exit code if the rights are missing.
param([switch]$Quiet)

$ErrorActionPreference = 'Stop'
$ProductName = 'NetSupp Classroom'

function Find-Product {
    $roots = @(
        [pscustomobject]@{ Path = 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall'; AllUsers = $true }
        [pscustomobject]@{ Path = 'HKLM:\Software\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall'; AllUsers = $true }
        [pscustomobject]@{ Path = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall'; AllUsers = $false }
    )
    foreach ($root in $roots) {
        Get-ChildItem $root.Path -ErrorAction SilentlyContinue | ForEach-Object {
            $entry = Get-ItemProperty $_.PSPath -ErrorAction SilentlyContinue
            if ($entry -and $entry.DisplayName -eq $ProductName) {
                [pscustomobject]@{ Code = $_.PSChildName; AllUsers = Test-Path 'HKLM:/Software/NetSupp/Installed' }
            }
        }
    }
}

function Say([string]$Text) {
    if ($Quiet) {
        Write-Output $Text
        return
    }
    try {
        Add-Type -AssemblyName PresentationFramework
        [System.Windows.MessageBox]::Show($Text, 'NetSupp Classroom') | Out-Null
    } catch {
        Write-Output $Text
    }
}

$product = @(Find-Product) | Select-Object -First 1
if (-not $product) {
    Say 'NetSupp Classroom is not installed on this computer.'
    exit 0
}

$admin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
    ).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if ($product.AllUsers -and -not $admin) {
    if ($Quiet) {
        Write-Output 'The product was installed for every user; run this as an administrator.'
        exit 3
    }
    # Ask Windows for an elevated run of this same script, then leave this one.
    $arguments = '-NoProfile -ExecutionPolicy Bypass -File "{0}"' -f $PSCommandPath
    Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $arguments
    exit 0
}

$log = if ($Quiet) { '/qn' } else { '/qb-!' }
$msiexec = Start-Process -FilePath 'msiexec.exe' `
    -ArgumentList ('/x "{0}" {1} REBOOT=ReallySuppress' -f $product.Code, $log) `
    -Wait -PassThru

switch ($msiexec.ExitCode) {
    0 { }
    1605 { }
    3010 { if (-not $Quiet) { Say 'NetSupp Classroom was removed. Windows needs a restart to finish.' } }
    default {
        if (-not $Quiet) {
            Say ('NetSupp Classroom was not completely removed (Windows Installer code {0}).' -f $msiexec.ExitCode)
        }
    }
}
exit $msiexec.ExitCode
