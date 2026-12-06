# Build the native uninstaller executable from resources/uninstall.cs and its
# embedded XAML. The compiler is the one that ships with Windows (.NET
# Framework 4.x); no NuGet package, no SDK and no PowerShell script are needed
# on the installed computer.
param(
    [string]$Out = 'target/uninstaller/NetSuppUninstall.exe'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$fw = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
if (-not (Test-Path (Join-Path $fw 'csc.exe'))) {
    $fw = Join-Path $env:WINDIR 'Microsoft.NET\Framework\v4.0.30319'
}
$csc = Join-Path $fw 'csc.exe'
if (-not (Test-Path $csc)) {
    throw "The .NET Framework C# compiler was not found under $env:WINDIR."
}

$source = Join-Path $root 'resources\uninstall.cs'
$xaml = Join-Path $root 'resources\uninstall.xaml'
$icon = Join-Path $root 'resources\netsupp.ico'
foreach ($file in @($source, $xaml, $icon)) {
    if (-not (Test-Path $file)) {
        throw "Missing $file"
    }
}

if (-not [IO.Path]::IsPathRooted($Out)) {
    $Out = Join-Path (Get-Location) $Out
}
$Out = [IO.Path]::GetFullPath($Out)
$outDir = Split-Path -Parent $Out
New-Item -ItemType Directory -Force -Path $outDir | Out-Null

$references = @(
    (Join-Path $fw 'WPF\PresentationFramework.dll'),
    (Join-Path $fw 'WPF\PresentationCore.dll'),
    (Join-Path $fw 'WPF\WindowsBase.dll'),
    (Join-Path $fw 'System.Xaml.dll'),
    (Join-Path $fw 'System.dll'),
    (Join-Path $fw 'System.Core.dll'),
    (Join-Path $fw 'System.Xml.dll')
)
foreach ($reference in $references) {
    if (-not (Test-Path $reference)) {
        throw "Missing reference $reference"
    }
}

$arguments = @(
    '/nologo',
    '/target:winexe',
    '/platform:anycpu',
    '/optimize+',
    '/codepage:65001',
    "/out:$Out",
    "/win32icon:$icon",
    "/resource:$xaml,NetSuppUninstall.xaml",
    "/resource:$icon,NetSupp.ico",
    $source
)
foreach ($reference in $references) {
    $arguments += "/reference:$reference"
}

& $csc @arguments
if ($LASTEXITCODE -ne 0) {
    throw "The uninstaller compiler returned $LASTEXITCODE."
}
Write-Output "uninstaller: $Out"
