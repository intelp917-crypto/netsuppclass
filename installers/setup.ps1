<#
.SYNOPSIS
    نصب‌کننده نت‌ساپ کلاس — انتخاب نقش استاد یا دانش‌آموز در زمان نصب.

.DESCRIPTION
    یک جادوگر فارسی (راست‌به‌چپ) با نشان دانشگاه ملی مهارت که:

    * نقش این رایانه را مشخص می‌کند:
        - «استاد»: کنسول مدیریت کلاس، میان‌بر و قواعد فایروال.
        - «دانش‌آموز»: فقط عامل پس‌زمینه در سینی سیستم، بدون پنجره و بدون
          دکمه خروج، به‌همراه نگهبان سامانه‌ای که در صورت بسته‌شدن دوباره آن را
          اجرا می‌کند.
    * فایل‌ها را در Program Files، داده‌ها را در ProgramData و میان‌برها را در
      Start Menu/Desktop قرار می‌دهد.
    * برای نصب به دسترسی مدیر نیاز دارد و خودش درخواست UAC می‌دهد.

    نصب بی‌صدا (برای تصویرسازی آزمایشگاه):
        .\setup.ps1 -Role Student -Code 66CSW0 -Silent
        .\setup.ps1 -Role Teacher -Silent
    حذف:
        .\setup.ps1 -Uninstall

.PARAMETER Role
    Teacher یا Student. در حالت بدون پارامتر، جادوگر نمایش داده می‌شود.

.PARAMETER Code
    کد ثبت شش‌رقمی کلاس (فقط دانش‌آموز).

.PARAMETER DeviceName
    نام نمایشی این رایانه در کنسول استاد (پیش‌فرض: نام کامپیوتر).

.PARAMETER InstallDir
    پوشه نصب (پیش‌فرض: %ProgramFiles%\NetSupp).

.PARAMETER Uninstall
    حذف نصب فعلی.

.PARAMETER PurgeData
    همراه حذف، داده‌های ثبت و گزارش‌ها هم پاک شوند.

.PARAMETER Silent
    بدون رابط گرافیکی.

.EXAMPLE
    .\setup.ps1
#>
[CmdletBinding()]
param(
    [ValidateSet('Teacher', 'Student')][string]$Role,
    [string]$Code,
    [string]$DeviceName,
    [string]$InstallDir = (Join-Path $env:ProgramFiles 'NetSupp'),
    [switch]$Uninstall,
    [switch]$PurgeData,
    [switch]$Silent,
    [switch]$NoElevate
)

$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$script:AppName = 'نت‌ساپ کلاس'
$script:University = 'دانشگاه ملی مهارت'
$script:Version = '0.2.0'
$script:DataDir = Join-Path $env:ProgramData 'NetSupp'
$script:LogBox = $null
$script:Result = $null
$script:LogoPath = Join-Path $PSScriptRoot 'National_University_of_Skills.png'
if (-not (Test-Path $script:LogoPath)) { $script:LogoPath = Join-Path $PSScriptRoot 'logo.png' }

# ---------------------------------------------------------------------------
# helpers
# ---------------------------------------------------------------------------

function Test-Admin {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = New-Object Security.Principal.WindowsPrincipal($identity)
    return $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
}

function Write-Step {
    param([string]$Text)
    Write-Host $Text
    if ($script:LogBox) {
        $script:LogBox.AppendText($Text + [Environment]::NewLine)
        $script:LogBox.SelectionStart = $script:LogBox.TextLength
        $script:LogBox.ScrollToCaret()
        [System.Windows.Forms.Application]::DoEvents()
    }
}

function Assert-Admin {
    if (-not (Test-Admin)) { throw 'برای نصب یا حذف، این برنامه را با دسترسی مدیر اجرا کنید.' }
}

function Copy-Payload {
    param([string]$Source, [string]$Destination)
    if (-not (Test-Path $Source)) { throw "فایل لازم برای نصب پیدا نشد: $Source" }
    New-Item -ItemType Directory -Force -Path $Destination | Out-Null
    Copy-Item $Source $Destination -Force
    return (Join-Path $Destination (Split-Path $Source -Leaf))
}

function New-Shortcut {
    param([string]$Path, [string]$Target, [string]$Arguments, [string]$WorkingDirectory, [string]$Icon)
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($Path)
    $shortcut.TargetPath = $Target
    $shortcut.Arguments = $Arguments
    $shortcut.WorkingDirectory = $WorkingDirectory
    if ($Icon) { $shortcut.IconLocation = "$Icon,0" }
    $shortcut.Description = 'نت‌ساپ کلاس — سامانه مدیریت کلاس درس'
    $shortcut.Save()
}

function Add-FirewallRule {
    param([string]$Name, [string]$Protocol, [int]$Port)
    # Windows 7 has no NetSecurity module, so fall back to netsh there.
    if (Get-Command New-NetFirewallRule -ErrorAction SilentlyContinue) {
        if (Get-NetFirewallRule -DisplayName $Name -ErrorAction SilentlyContinue) { return }
        New-NetFirewallRule -DisplayName $Name -Direction Inbound -Protocol $Protocol `
            -LocalPort $Port -Action Allow -Profile Domain, Private | Out-Null
    } else {
        & netsh.exe advfirewall firewall show rule name="$Name" | Out-Null
        if ($LASTEXITCODE -eq 0) { return }
        & netsh.exe advfirewall firewall add rule name="$Name" dir=in action=allow `
            protocol=$Protocol localport=$Port profile=domain,private | Out-Null
    }
    Write-Step "قاعده فایروال ساخته شد: $Name ($Protocol $Port)"
}

function Remove-FirewallRule {
    param([string]$Name)
    if (Get-Command Remove-NetFirewallRule -ErrorAction SilentlyContinue) {
        Get-NetFirewallRule -DisplayName $Name -ErrorAction SilentlyContinue |
            Remove-NetFirewallRule -ErrorAction SilentlyContinue
    } else {
        & netsh.exe advfirewall firewall delete rule name="$Name" | Out-Null
    }
}

function Set-UninstallEntry {
    param([string]$Role, [string]$InstallDir)
    $key = 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NetSupp'
    New-Item -Path $key -Force | Out-Null
    $label = if ($Role -eq 'Teacher') { 'کنسول استاد' } else { 'عامل دانش‌آموز' }
    Set-ItemProperty -Path $key -Name DisplayName -Value "نت‌ساپ کلاس — $label"
    Set-ItemProperty -Path $key -Name DisplayVersion -Value $script:Version
    Set-ItemProperty -Path $key -Name Publisher -Value $script:University
    Set-ItemProperty -Path $key -Name InstallLocation -Value $InstallDir
    Set-ItemProperty -Path $key -Name DisplayIcon -Value (Join-Path $InstallDir 'netsupp.ico')
    Set-ItemProperty -Path $key -Name NoModify -Value 1 -Type DWord
    Set-ItemProperty -Path $key -Name NoRepair -Value 1 -Type DWord
    Set-ItemProperty -Path $key -Name UninstallString -Value (
        'powershell.exe -NoProfile -ExecutionPolicy Bypass -File "{0}" -Uninstall' -f (Join-Path $InstallDir 'setup.ps1')
    )
}

function Stop-NetSuppProcesses {
    Get-Process netsupp-agent, netsupp-console -ErrorAction SilentlyContinue |
        Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 400
}

# The watchdog task needs an executable path with spaces (Program Files) and an
# argument list. Passing that through `schtasks /tr` mangles the quotes, so use
# the ScheduledTasks module (Windows 8+) which stores Command and Arguments
# separately, and fall back to a short (8.3) path on Windows 7.
function Register-WatchdogTask {
    param([string]$Agent, [string]$DataDir)
    if (Get-Command Register-ScheduledTask -ErrorAction SilentlyContinue) {
        $action = New-ScheduledTaskAction -Execute $Agent -Argument "watch --config `"$DataDir`""
        $trigger = New-ScheduledTaskTrigger -AtStartup
        $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
        $settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
            -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
        Register-ScheduledTask -TaskName 'NetSuppWatchdog' -Action $action -Trigger $trigger `
            -Principal $principal -Settings $settings -Force | Out-Null
        Start-ScheduledTask -TaskName 'NetSuppWatchdog'
        return
    }
    try {
        $short = (New-Object -ComObject Scripting.FileSystemObject).GetFile($Agent).ShortPath
    } catch {
        $short = $Agent
    }
    if ($short -match '\s') {
        throw 'ساخت وظیفه نگهبان روی این ویندوز ممکن نشد (مسیر دارای فاصله و بدون نام کوتاه).'
    }
    & schtasks.exe /create /tn 'NetSuppWatchdog' /tr "$short watch --config $DataDir" `
        /sc onstart /ru SYSTEM /rl highest /f | Out-Null
    if ($LASTEXITCODE -ne 0) { throw 'ساخت وظیفه نگهبان ناموفق بود.' }
    & schtasks.exe /run /tn 'NetSuppWatchdog' | Out-Null
}

function Remove-WatchdogTask {
    if (Get-Command Unregister-ScheduledTask -ErrorAction SilentlyContinue) {
        Unregister-ScheduledTask -TaskName 'NetSuppWatchdog' -Confirm:$false -ErrorAction SilentlyContinue
    } else {
        & schtasks.exe /delete /tn 'NetSuppWatchdog' /f 2>$null | Out-Null
    }
}

function Remove-LegacyService {
    if (Get-Service -Name 'NetSuppAgent' -ErrorAction SilentlyContinue) {
        & sc.exe stop NetSuppAgent | Out-Null
        & sc.exe delete NetSuppAgent | Out-Null
        Write-Step 'سرویس قدیمی عامل حذف شد.'
    }
}

# ---------------------------------------------------------------------------
# install: student
# ---------------------------------------------------------------------------

function Install-Student {
    param([string]$Code, [string]$DeviceName, [string]$InstallDir)

    if ($Code -notmatch '^[0-9A-Za-z]{6}$') {
        throw 'کد ثبت باید دقیقاً شش نویسه (حرف یا رقم) باشد.'
    }
    $Code = $Code.Trim().ToUpperInvariant()
    Stop-NetSuppProcesses
    Remove-LegacyService

    $agent = Copy-Payload (Join-Path $PSScriptRoot 'netsupp-agent.exe') $InstallDir
    if (Test-Path (Join-Path $PSScriptRoot 'netsupp.ico')) {
        Copy-Item (Join-Path $PSScriptRoot 'netsupp.ico') $InstallDir -Force
    }
    if (Test-Path $script:LogoPath) {
        Copy-Item $script:LogoPath (Join-Path $InstallDir 'National_University_of_Skills.png') -Force
    }
    Copy-Item $PSCommandPath (Join-Path $InstallDir 'setup.ps1') -Force
    Write-Step "عامل در $InstallDir نصب شد."

    # --- data directory -----------------------------------------------------
    New-Item -ItemType Directory -Force -Path $script:DataDir | Out-Null
    if (-not $DeviceName) { $DeviceName = $env:COMPUTERNAME }

    $configPath = Join-Path $script:DataDir 'agent.json'
    $config = [ordered]@{
        device_name            = $DeviceName
        session_port           = 47824
        data_dir               = $script:DataDir
        log_level              = 'info'
        # کلاس درس: دانش‌آموز هیچ پیام یا تأییدی برای اقدام‌های استاد نمی‌بیند.
        activity_notifications = $false
        allow_admin_commands   = $true
        allow_screen_monitoring = $true
        enrollment_code        = $Code
    }
    if (Test-Path $configPath) {
        try {
            $existing = Get-Content $configPath -Raw -Encoding UTF8 | ConvertFrom-Json
            # A reinstall must not throw away an existing console pin.
            if ($existing.PSObject.Properties.Name -contains 'enrollment_code' -and $existing.enrollment_code) {
                $config.enrollment_code = $existing.enrollment_code
            }
            if ($existing.device_name) { $config.device_name = $existing.device_name }
        } catch { Write-Step 'پیکربندی قبلی خوانده نشد؛ پیکربندی تازه نوشته می‌شود.' }
    }
    $json = $config | ConvertTo-Json -Depth 4
    [System.IO.File]::WriteAllText($configPath, $json, (New-Object System.Text.UTF8Encoding $false))
    Write-Step "پیکربندی نوشته شد: $configPath"

    # Standard students must be able to write the identity/audit files, but not
    # to install software elsewhere.
    & icacls $script:DataDir /grant '*S-1-5-32-545:(OI)(CI)M' /T /C /Q | Out-Null
    Write-Step 'دسترسی نوشتن پوشه داده برای کاربران تنظیم شد.'

    Add-FirewallRule -Name 'NetSupp Agent Discovery' -Protocol UDP -Port 47823
    Add-FirewallRule -Name 'NetSupp Agent Session' -Protocol TCP -Port 47824

    # --- autostart in every interactive session ----------------------------
    $startup = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\StartUp'
    New-Item -ItemType Directory -Force -Path $startup | Out-Null
    New-Shortcut -Path (Join-Path $startup 'NetSupp Agent.lnk') `
        -Target $agent -Arguments "run --config `"$script:DataDir`"" `
        -WorkingDirectory $InstallDir -Icon (Join-Path $InstallDir 'netsupp.ico')
    Write-Step 'میان‌بر شروع خودکار برای همه کاربران ساخته شد.'

    # --- SYSTEM watchdog ----------------------------------------------------
    Register-WatchdogTask -Agent $agent -DataDir $script:DataDir
    Write-Step 'نگهبان سامانه‌ای نصب و اجرا شد (راه‌اندازی مجدد خودکار عامل).'

    Set-UninstallEntry -Role 'Student' -InstallDir $InstallDir
    Write-Step 'ثبت در فهرست «برنامه‌ها و ویژگی‌ها» انجام شد.'

    # --- start now ----------------------------------------------------------
    Start-Process -FilePath $agent -ArgumentList "run --config `"$script:DataDir`"" -WindowStyle Hidden
    Write-Step 'عامل همین حالا در نشست کاربر اجرا شد؛ آیکون آن در سینی سیستم است.'
    Start-Sleep -Milliseconds 600
    $running = Get-Process netsupp-agent -ErrorAction SilentlyContinue
    if ($running) {
        Write-Step 'بررسی: فرایند عامل در حال اجراست.'
    } else {
        Write-Step 'هشدار: فرایند عامل بلافاصله بسته شد؛ گزارش را در ProgramData\NetSupp ببینید.'
    }
}

# ---------------------------------------------------------------------------
# install: teacher
# ---------------------------------------------------------------------------

function Install-Teacher {
    param([string]$InstallDir, [switch]$StartAfter)

    Stop-NetSuppProcesses
    $console = Copy-Payload (Join-Path $PSScriptRoot 'netsupp-console.exe') $InstallDir
    if (Test-Path (Join-Path $PSScriptRoot 'netsupp.ico')) {
        Copy-Item (Join-Path $PSScriptRoot 'netsupp.ico') $InstallDir -Force
    }
    if (Test-Path $script:LogoPath) {
        Copy-Item $script:LogoPath (Join-Path $InstallDir 'National_University_of_Skills.png') -Force
    }
    Copy-Item $PSCommandPath (Join-Path $InstallDir 'setup.ps1') -Force
    Write-Step "کنسول استاد در $InstallDir نصب شد."

    $icon = Join-Path $InstallDir 'netsupp.ico'
    $desktop = [Environment]::GetFolderPath('CommonDesktopDirectory')
    New-Shortcut -Path (Join-Path $desktop 'نت‌ساپ کلاس.lnk') -Target $console `
        -Arguments '' -WorkingDirectory $InstallDir -Icon $icon
    $programs = Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs'
    New-Shortcut -Path (Join-Path $programs 'نت‌ساپ کلاس.lnk') -Target $console `
        -Arguments '' -WorkingDirectory $InstallDir -Icon $icon
    Write-Step 'میان‌برهای میزکار و منوی شروع ساخته شد.'

    Add-FirewallRule -Name 'NetSupp Console Discovery' -Protocol UDP -Port 47823
    Set-UninstallEntry -Role 'Teacher' -InstallDir $InstallDir
    Write-Step 'ثبت در فهرست «برنامه‌ها و ویژگی‌ها» انجام شد.'

    if ($StartAfter) {
        Start-Process -FilePath $console -WorkingDirectory $InstallDir
        Write-Step 'کنسول اجرا شد.'
    }
}

# ---------------------------------------------------------------------------
# uninstall
# ---------------------------------------------------------------------------

function Uninstall-NetSupp {
    param([string]$InstallDir, [switch]$PurgeData)

    Stop-NetSuppProcesses
    Remove-WatchdogTask
    Write-Step 'نگهبان حذف شد.'

    Remove-Item (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\StartUp\NetSupp Agent.lnk') -Force -ErrorAction SilentlyContinue
    Remove-Item (Join-Path ([Environment]::GetFolderPath('CommonDesktopDirectory')) 'نت‌ساپ کلاس.lnk') -Force -ErrorAction SilentlyContinue
    Remove-Item (Join-Path $env:ProgramData 'Microsoft\Windows\Start Menu\Programs\نت‌ساپ کلاس.lnk') -Force -ErrorAction SilentlyContinue
    Write-Step 'میان‌برها حذف شدند.'

    Remove-FirewallRule 'NetSupp Agent Discovery'
    Remove-FirewallRule 'NetSupp Agent Session'
    Remove-FirewallRule 'NetSupp Console Discovery'
    Write-Step 'قواعد فایروال حذف شدند.'

    Remove-Item 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\NetSupp' -Recurse -Force -ErrorAction SilentlyContinue

    if ($PurgeData) {
        Remove-Item $script:DataDir -Recurse -Force -ErrorAction SilentlyContinue
        Write-Step 'داده‌های ثبت و گزارش‌ها پاک شدند.'
    }
    Remove-Item $InstallDir -Recurse -Force -ErrorAction SilentlyContinue
    Write-Step 'نصب حذف شد.'
}

# ---------------------------------------------------------------------------
# GUI
# ---------------------------------------------------------------------------

function Show-SetupWizard {
    $form = New-Object System.Windows.Forms.Form
    $form.Text = "$($script:AppName) — نصب"
    $form.Size = New-Object System.Drawing.Size(800, 720)
    $form.StartPosition = 'CenterScreen'
    $form.FormBorderStyle = 'FixedDialog'
    $form.MaximizeBox = $false
    $form.MinimizeBox = $false
    $form.BackColor = [System.Drawing.Color]::FromArgb(244, 247, 251)
    $form.Font = New-Object System.Drawing.Font('Tahoma', 9)
    $form.RightToLeft = 'Yes'

    $header = New-Object System.Windows.Forms.Panel
    $header.Dock = 'Top'
    $header.Height = 132
    $header.BackColor = [System.Drawing.Color]::White
    $header.BorderStyle = 'FixedSingle'
    $form.Controls.Add($header)

    if (Test-Path $script:LogoPath) {
        $logo = New-Object System.Windows.Forms.PictureBox
        $logo.Location = New-Object System.Drawing.Point(30, 14)
        $logo.Size = New-Object System.Drawing.Size(76, 98)
        $logo.SizeMode = 'Zoom'
        $logo.Image = [System.Drawing.Image]::FromFile($script:LogoPath)
        $header.Controls.Add($logo)
    }

    $title = New-Object System.Windows.Forms.Label
    $title.Text = "نصب $($script:AppName)"
    $title.Font = New-Object System.Drawing.Font('Tahoma', 15, [System.Drawing.FontStyle]::Bold)
    $title.ForeColor = [System.Drawing.Color]::FromArgb(22, 62, 120)
    $title.Location = New-Object System.Drawing.Point(130, 26)
    $title.Size = New-Object System.Drawing.Size(620, 38)
    $header.Controls.Add($title)

    $subtitle = New-Object System.Windows.Forms.Label
    $subtitle.Text = "$($script:University) — سامانه مدیریت و پایش کلاس درس"
    $subtitle.Location = New-Object System.Drawing.Point(132, 66)
    $subtitle.Size = New-Object System.Drawing.Size(620, 26)
    $header.Controls.Add($subtitle)

    $version = New-Object System.Windows.Forms.Label
    $version.Text = "نسخه $($script:Version)"
    $version.ForeColor = [System.Drawing.Color]::Gray
    $version.Location = New-Object System.Drawing.Point(132, 94)
    $version.Size = New-Object System.Drawing.Size(300, 22)
    $header.Controls.Add($version)

    $roleLabel = New-Object System.Windows.Forms.Label
    $roleLabel.Text = 'این رایانه در کلاس چه نقشی دارد؟'
    $roleLabel.Location = New-Object System.Drawing.Point(30, 150)
    $roleLabel.Size = New-Object System.Drawing.Size(500, 24)
    $roleLabel.Font = New-Object System.Drawing.Font('Tahoma', 9.5, [System.Drawing.FontStyle]::Bold)
    $form.Controls.Add($roleLabel)

    $studentRadio = New-Object System.Windows.Forms.RadioButton
    $studentRadio.Text = 'دانش‌آموز — عامل پس‌زمینه در سینی سیستم'
    $studentRadio.Location = New-Object System.Drawing.Point(30, 178)
    $studentRadio.Size = New-Object System.Drawing.Size(360, 26)
    $form.Controls.Add($studentRadio)

    $teacherRadio = New-Object System.Windows.Forms.RadioButton
    $teacherRadio.Text = 'استاد — کنسول مدیریت کلاس'
    $teacherRadio.Location = New-Object System.Drawing.Point(410, 178)
    $teacherRadio.Size = New-Object System.Drawing.Size(340, 26)
    $form.Controls.Add($teacherRadio)

    # student options
    $studentPanel = New-Object System.Windows.Forms.GroupBox
    $studentPanel.Text = 'مشخصات دستگاه دانش‌آموز'
    $studentPanel.Location = New-Object System.Drawing.Point(30, 212)
    $studentPanel.Size = New-Object System.Drawing.Size(720, 138)
    $form.Controls.Add($studentPanel)

    $codeLabel = New-Object System.Windows.Forms.Label
    $codeLabel.Text = 'کد ثبت کلاس (شش نویسه):'
    $codeLabel.Location = New-Object System.Drawing.Point(470, 32)
    $codeLabel.Size = New-Object System.Drawing.Size(210, 24)
    $studentPanel.Controls.Add($codeLabel)

    $codeBox = New-Object System.Windows.Forms.TextBox
    $codeBox.Location = New-Object System.Drawing.Point(300, 30)
    $codeBox.Size = New-Object System.Drawing.Size(160, 26)
    $codeBox.MaxLength = 6
    $codeBox.CharacterCasing = 'Upper'
    $codeBox.TextAlign = 'Center'
    $codeBox.Font = New-Object System.Drawing.Font('Consolas', 12, [System.Drawing.FontStyle]::Bold)
    $studentPanel.Controls.Add($codeBox)
    if ($Code) { $codeBox.Text = $Code }

    $codeHelp = New-Object System.Windows.Forms.Label
    $codeHelp.Text = 'این کد در کنسول استاد نمایش داده می‌شود.'
    $codeHelp.ForeColor = [System.Drawing.Color]::Gray
    $codeHelp.Location = New-Object System.Drawing.Point(300, 58)
    $codeHelp.Size = New-Object System.Drawing.Size(380, 22)
    $studentPanel.Controls.Add($codeHelp)

    $nameLabel = New-Object System.Windows.Forms.Label
    $nameLabel.Text = 'نام این رایانه در کلاس:'
    $nameLabel.Location = New-Object System.Drawing.Point(470, 88)
    $nameLabel.Size = New-Object System.Drawing.Size(210, 24)
    $studentPanel.Controls.Add($nameLabel)

    $nameBox = New-Object System.Windows.Forms.TextBox
    $nameBox.Location = New-Object System.Drawing.Point(300, 86)
    $nameBox.Size = New-Object System.Drawing.Size(160, 26)
    $nameBox.Text = $(if ($DeviceName) { $DeviceName } else { $env:COMPUTERNAME })
    $studentPanel.Controls.Add($nameBox)

    $studentNote = New-Object System.Windows.Forms.Label
    $studentNote.Text = 'عامل بدون پنجره و بدون دکمه خروج نصب می‌شود؛ دانش‌آموز برای اقدام‌های استاد هیچ پیام یا تأییدی نمی‌بیند.'
    $studentNote.ForeColor = [System.Drawing.Color]::FromArgb(120, 60, 0)
    $studentNote.Location = New-Object System.Drawing.Point(26, 112)
    $studentNote.Size = New-Object System.Drawing.Size(660, 22)
    $studentPanel.Controls.Add($studentNote)

    # teacher options
    $teacherPanel = New-Object System.Windows.Forms.GroupBox
    $teacherPanel.Text = 'کنسول استاد'
    $teacherPanel.Location = New-Object System.Drawing.Point(30, 212)
    $teacherPanel.Size = New-Object System.Drawing.Size(720, 138)
    $teacherPanel.Visible = $false
    $form.Controls.Add($teacherPanel)

    $teacherNote = New-Object System.Windows.Forms.Label
    $teacherNote.Text = "کنسول، دستگاه‌های دانش‌آموز را خودکار پیدا می‌کند، تصویر آن‌ها را نشان می‌دهد و امکان پخش صفحه استاد، قفل کلاس، بی‌صدا کردن، پیام گروهی و گزارش حضور را می‌دهد.`nهمه اقدام‌ها در گزارش تغییرناپذیر ثبت می‌شوند. برای استفاده، به‌همراه عامل دانش‌آموز روی شبکه آزمایشگاه اجرا شود."
    $teacherNote.Location = New-Object System.Drawing.Point(26, 30)
    $teacherNote.Size = New-Object System.Drawing.Size(660, 84)
    $teacherPanel.Controls.Add($teacherNote)

    $startAfter = New-Object System.Windows.Forms.CheckBox
    $startAfter.Text = 'پس از نصب، کنسول اجرا شود'
    $startAfter.Checked = $true
    $startAfter.Location = New-Object System.Drawing.Point(30, 360)
    $startAfter.Size = New-Object System.Drawing.Size(300, 24)
    $form.Controls.Add($startAfter)

    $pathLabel = New-Object System.Windows.Forms.Label
    $pathLabel.Text = 'پوشه نصب:'
    $pathLabel.Location = New-Object System.Drawing.Point(30, 392)
    $pathLabel.Size = New-Object System.Drawing.Size(120, 24)
    $form.Controls.Add($pathLabel)

    $pathBox = New-Object System.Windows.Forms.TextBox
    $pathBox.Location = New-Object System.Drawing.Point(30, 416)
    $pathBox.Size = New-Object System.Drawing.Size(620, 26)
    $pathBox.Text = $InstallDir
    $pathBox.TextAlign = 'Left'
    $form.Controls.Add($pathBox)

    $browse = New-Object System.Windows.Forms.Button
    $browse.Text = 'تغییر…'
    $browse.Location = New-Object System.Drawing.Point(660, 414)
    $browse.Size = New-Object System.Drawing.Size(90, 28)
    $form.Controls.Add($browse)

    $logLabel = New-Object System.Windows.Forms.Label
    $logLabel.Text = 'گزارش نصب:'
    $logLabel.Location = New-Object System.Drawing.Point(30, 454)
    $logLabel.Size = New-Object System.Drawing.Size(200, 22)
    $form.Controls.Add($logLabel)

    $log = New-Object System.Windows.Forms.TextBox
    $log.Location = New-Object System.Drawing.Point(30, 478)
    $log.Size = New-Object System.Drawing.Size(720, 110)
    $log.Multiline = $true
    $log.ReadOnly = $true
    $log.ScrollBars = 'Vertical'
    $log.BackColor = [System.Drawing.Color]::White
    $log.Font = New-Object System.Drawing.Font('Consolas', 9)
    $log.RightToLeft = 'No'
    $form.Controls.Add($log)
    $script:LogBox = $log

    $status = New-Object System.Windows.Forms.Label
    $status.Text = 'برای شروع، نقش را انتخاب کنید.'
    $status.Location = New-Object System.Drawing.Point(30, 596)
    $status.Size = New-Object System.Drawing.Size(520, 24)
    $form.Controls.Add($status)

    $installButton = New-Object System.Windows.Forms.Button
    $installButton.Text = 'نصب'
    $installButton.Location = New-Object System.Drawing.Point(560, 622)
    $installButton.Size = New-Object System.Drawing.Size(120, 36)
    $installButton.BackColor = [System.Drawing.Color]::FromArgb(30, 95, 180)
    $installButton.ForeColor = [System.Drawing.Color]::White
    $installButton.FlatStyle = 'Flat'
    $form.Controls.Add($installButton)

    $cancelButton = New-Object System.Windows.Forms.Button
    $cancelButton.Text = 'انصراف'
    $cancelButton.Location = New-Object System.Drawing.Point(682, 622)
    $cancelButton.Size = New-Object System.Drawing.Size(68, 36)
    $cancelButton.DialogResult = 'Cancel'
    $form.Controls.Add($cancelButton)
    $form.CancelButton = $cancelButton

    $studentRadio.Checked = ($Role -ne 'Teacher')
    $studentPanel.Visible = $studentRadio.Checked
    $teacherPanel.Visible = -not $studentRadio.Checked
    $startAfter.Visible = -not $studentRadio.Checked

    $studentRadio.add_CheckedChanged({
        $studentPanel.Visible = $studentRadio.Checked
        $teacherPanel.Visible = -not $studentRadio.Checked
        $startAfter.Visible = -not $studentRadio.Checked
    })

    $browse.add_Click({
        $dialog = New-Object System.Windows.Forms.FolderBrowserDialog
        $dialog.SelectedPath = $pathBox.Text
        if ($dialog.ShowDialog() -eq 'OK') { $pathBox.Text = $dialog.SelectedPath }
    })

    $installButton.add_Click({
        $target = $pathBox.Text.Trim()
        if (-not $target) {
            [System.Windows.Forms.MessageBox]::Show('پوشه نصب را مشخص کنید.', 'خطا', 'OK', 'Warning') | Out-Null
            return
        }
        if ($studentRadio.Checked -and $codeBox.Text -notmatch '^[0-9A-Za-z]{6}$') {
            [System.Windows.Forms.MessageBox]::Show('کد ثبت باید دقیقاً شش نویسه باشد.', 'کد ثبت نامعتبر', 'OK', 'Warning') | Out-Null
            return
        }
        $installButton.Enabled = $false
        $studentRadio.Enabled = $false
        $teacherRadio.Enabled = $false
        $codeBox.Enabled = $false
        $nameBox.Enabled = $false
        $pathBox.Enabled = $false
        $browse.Enabled = $false
        $status.Text = 'در حال نصب…'
        try {
            if ($studentRadio.Checked) {
                Install-Student -Code $codeBox.Text -DeviceName $nameBox.Text.Trim() -InstallDir $target
            } else {
                Install-Teacher -InstallDir $target -StartAfter:$startAfter.Checked
            }
            $status.Text = 'نصب با موفقیت انجام شد.'
            [System.Windows.Forms.MessageBox]::Show(
                "نصب کامل شد.`n`n$($script:University) — $($script:AppName)",
                'پایان نصب', 'OK', 'Information') | Out-Null
            $form.DialogResult = 'OK'
            $form.Close()
        } catch {
            $status.Text = "خطا: $($_.Exception.Message)"
            Write-Step "خطا: $($_.Exception.Message)"
            [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'نصب ناموفق', 'OK', 'Error') | Out-Null
            $installButton.Enabled = $true
            $studentRadio.Enabled = $true
            $teacherRadio.Enabled = $true
            $codeBox.Enabled = $true
            $nameBox.Enabled = $true
            $pathBox.Enabled = $true
            $browse.Enabled = $true
        }
    })

    [void]$form.ShowDialog()
    $script:LogBox = $null
}

# ---------------------------------------------------------------------------
# elevation + entry point
# ---------------------------------------------------------------------------

$isAdmin = Test-Admin
if (-not $isAdmin) {
    if ($NoElevate) {
        [System.Windows.Forms.MessageBox]::Show('برای ادامه، برنامه باید با دسترسی مدیر اجرا شود.', 'دسترسی مدیر لازم است', 'OK', 'Error') | Out-Null
        exit 5
    }
    Write-Host 'درخواست دسترسی مدیر…'
    try {
        # Stage a copy: a self-extracting package deletes its temporary folder when
        # the first (unelevated) process exits, and the elevated process still has
        # to read these files.
        $stage = Join-Path $env:TEMP ('NetSuppSetup-' + [guid]::NewGuid().ToString('N').Substring(0, 8))
        New-Item -ItemType Directory -Force -Path $stage | Out-Null
        Copy-Item (Join-Path $PSScriptRoot '*') $stage -Recurse -Force
        $arguments = @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-File', (Join-Path $stage 'setup.ps1'), '-NoElevate')
        if ($Role) { $arguments += @('-Role', $Role) }
        if ($Code) { $arguments += @('-Code', $Code) }
        if ($DeviceName) { $arguments += @('-DeviceName', "`"$DeviceName`"") }
        if ($InstallDir) { $arguments += @('-InstallDir', "`"$InstallDir`"") }
        if ($Uninstall) { $arguments += '-Uninstall' }
        if ($PurgeData) { $arguments += '-PurgeData' }
        if ($Silent) { $arguments += '-Silent' }
        Start-Process -FilePath 'powershell.exe' -Verb RunAs -ArgumentList $arguments
        exit 0
    } catch {
        [System.Windows.Forms.MessageBox]::Show('درخواست دسترسی مدیر لغو شد.', 'نصب متوقف شد', 'OK', 'Warning') | Out-Null
        exit 6
    }
}

if ($Uninstall) {
    if ($Silent) {
        Uninstall-NetSupp -InstallDir $InstallDir -PurgeData:$PurgeData
        exit 0
    }
    $answer = [System.Windows.Forms.MessageBox]::Show(
        "نت‌ساپ کلاس حذف شود؟`n`nآیا داده‌های ثبت، گزارش‌ها و تنظیمات هم پاک شوند؟",
        'حذف نت‌ساپ کلاس',
        [System.Windows.Forms.MessageBoxButtons]::YesNoCancel,
        [System.Windows.Forms.MessageBoxIcon]::Question)
    if ($answer -eq 'Cancel') { exit 0 }
    Uninstall-NetSupp -InstallDir $InstallDir -PurgeData:($answer -eq 'Yes')
    [System.Windows.Forms.MessageBox]::Show('حذف کامل شد.', 'پایان', 'OK', 'Information') | Out-Null
    exit 0
}

Assert-Admin
try {
    if ($Silent -or $Role) {
        if (-not $Role) { throw 'در حالت بی‌صدا، پارامتر -Role الزامی است (Teacher یا Student).' }
        if ($Role -eq 'Student') {
            Install-Student -Code $Code -DeviceName $DeviceName -InstallDir $InstallDir
        } else {
            Install-Teacher -InstallDir $InstallDir -StartAfter
        }
        exit 0
    }
    Show-SetupWizard
    exit 0
} catch {
    Write-Host "خطا: $($_.Exception.Message)" -ForegroundColor Red
    if (-not $Silent) {
        [System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'نصب ناموفق', 'OK', 'Error') | Out-Null
    }
    exit 1
}
