# The uninstaller that ships beside the programs: it finds the product that is
# installed (per user or per machine), asks Windows for the rights a machine
# install needs, and lets msiexec remove it. `-Quiet` is for tools and tests:
# no window, no questions, and a non-zero exit code if the rights are missing.
#
# The interactive path is a small WPF window, not a MessageBox: the same paper,
# teal and icon as the console, one clear confirmation, an optional data
# removal choice, and a progress state while Windows Installer works.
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
                [pscustomobject]@{
                    Code = $_.PSChildName
                    Version = $entry.DisplayVersion
                    Location = $entry.InstallLocation
                    AllUsers = Test-Path 'HKLM:/Software/NetSupp/Installed'
                }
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

function Invoke-Remove([string]$Code, [bool]$RemoveData) {
    $arguments = '/x "{0}" /qn REBOOT=ReallySuppress' -f $Code
    if ($RemoveData) { $arguments += ' REMOVEDATA=1' }
    $process = Start-Process -FilePath 'msiexec.exe' -ArgumentList $arguments -Wait -PassThru
    return $process.ExitCode
}

function Show-Uninstaller([string]$Code, [string]$Version, [string]$Location) {
    Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase

    [xml]$xaml = @'
<Window xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
        xmlns:x="http://schemas.microsoft.com/winfx/2006/xaml"
        Title="NetSupp Classroom" Width="560" Height="400"
        WindowStartupLocation="CenterScreen" ResizeMode="NoResize"
        WindowStyle="None" AllowsTransparency="True" Background="Transparent"
        FlowDirection="RightToLeft" FontFamily="Segoe UI">
  <Border x:Name="Shell" CornerRadius="20" Background="#F4F6F4"
          BorderBrush="#DDE3DE" BorderThickness="1">
    <Border.Effect>
      <DropShadowEffect BlurRadius="26" ShadowDepth="4" Opacity="0.22" Color="#0D1B16"/>
    </Border.Effect>
    <Grid>
      <Grid.RowDefinitions>
        <RowDefinition Height="82"/>
        <RowDefinition Height="*"/>
        <RowDefinition Height="64"/>
      </Grid.RowDefinitions>

      <Border x:Name="TitleBar" Grid.Row="0" Background="#0B5D4E" CornerRadius="20,20,0,0">
        <Grid Margin="22,14">
          <Image x:Name="AppIcon" Width="38" Height="38" HorizontalAlignment="Right"
                 VerticalAlignment="Center" RenderOptions.BitmapScalingMode="HighQuality"/>
          <StackPanel HorizontalAlignment="Right" Margin="0,0,54,0" VerticalAlignment="Center">
            <TextBlock Text="نتساپ کلاس" Foreground="White" FontSize="17" FontWeight="SemiBold"/>
            <TextBlock x:Name="HeaderSub" Text="حذف برنامه" Foreground="#C8E6DA" FontSize="11"/>
          </StackPanel>
          <Button x:Name="CloseButton" Content="×" FontSize="20" Width="30" Height="30"
                  HorizontalAlignment="Left" VerticalAlignment="Top" Background="Transparent"
                  Foreground="White" BorderThickness="0" Cursor="Hand"/>
        </Grid>
      </Border>

      <Grid Grid.Row="1" Margin="28,24,28,0">
        <StackPanel x:Name="ConfirmPanel">
          <TextBlock Text="این برنامه از این رایانه حذف شود؟" FontSize="22" FontWeight="SemiBold"
                     Foreground="#0D1B16" TextWrapping="Wrap"/>
          <TextBlock x:Name="ProductLine" Text="" FontSize="12" Foreground="#52655D" Margin="0,6,0,0"/>
          <TextBlock Text="برنامه و میان‌برها پاک می‌شوند. داده‌های محلی (settings، پایگاه داده و گزارش‌ها) به‌صورت پیش‌فرض می‌مانند."
                     FontSize="13" Foreground="#52655D" TextWrapping="Wrap" Margin="0,18,0,0" LineHeight="26"/>
          <CheckBox x:Name="DataCheck" Content="داده‌های محلی هم پاک شوند" FontSize="13"
                    Foreground="#0D1B16" Margin="0,20,0,0" HorizontalAlignment="Right"/>
          <TextBlock Text="اگر این گزینه را انتخاب کنید، تنظیمات، پایگاه داده و گزارش‌های حضور هم حذف می‌شوند."
                     FontSize="11" Foreground="#7A8B83" TextWrapping="Wrap" Margin="0,6,0,0"/>
        </StackPanel>

        <StackPanel x:Name="ProgressPanel" Visibility="Collapsed">
          <TextBlock x:Name="ProgressTitle" Text="در حال حذف نتساپ کلاس" FontSize="22"
                     FontWeight="SemiBold" Foreground="#0D1B16"/>
          <TextBlock Text="لطفاً چند لحظه صبر کنید؛ Windows Installer در حال پاک‌کردن فایل‌ها و میان‌برهاست."
                     FontSize="13" Foreground="#52655D" TextWrapping="Wrap" Margin="0,12,0,0"/>
          <ProgressBar x:Name="Bar" IsIndeterminate="True" Height="8" Margin="0,26,0,0"
                       Foreground="#0B5D4E" Background="#DDE3DE" BorderThickness="0"/>
          <TextBlock x:Name="ProgressText" Text="این پنجره را نبندید." FontSize="11"
                     Foreground="#7A8B83" Margin="0,12,0,0"/>
        </StackPanel>

        <StackPanel x:Name="ResultPanel" Visibility="Collapsed">
          <TextBlock x:Name="ResultTitle" Text="" FontSize="22" FontWeight="SemiBold"
                     Foreground="#0D1B16" TextWrapping="Wrap"/>
          <TextBlock x:Name="ResultText" Text="" FontSize="13" Foreground="#52655D"
                     TextWrapping="Wrap" Margin="0,12,0,0" LineHeight="26"/>
        </StackPanel>
      </Grid>

      <Border Grid.Row="2" BorderBrush="#DDE3DE" BorderThickness="0,1,0,0" Margin="0">
        <Grid Margin="22,0">
          <TextBlock Text="NetSupp Classroom" FontSize="10" Foreground="#7A8B83"
                     VerticalAlignment="Center" HorizontalAlignment="Right"/>
          <StackPanel Orientation="Horizontal" HorizontalAlignment="Left" VerticalAlignment="Center">
            <Button x:Name="CancelButton" Content="انصراف" Width="92" Height="34" Margin="0,0,8,0"
                    Background="#FFFFFF" Foreground="#0D1B16" BorderBrush="#DDE3DE"
                    BorderThickness="1" Cursor="Hand"/>
            <Button x:Name="RemoveButton" Content="حذف" Width="92" Height="34"
                    Background="#A32B22" Foreground="White" BorderThickness="0" Cursor="Hand"/>
            <Button x:Name="DoneButton" Content="بستن" Width="92" Height="34" Visibility="Collapsed"
                    Background="#0B5D4E" Foreground="White" BorderThickness="0" Cursor="Hand"/>
          </StackPanel>
        </Grid>
      </Border>
    </Grid>
  </Border>
</Window>
'@

    $reader = New-Object System.Xml.XmlNodeReader $xaml
    $window = [Windows.Markup.XamlReader]::Load($reader)
    $script:exitCode = 0
    $script:busy = $false
    $script:msi = $null
    $script:timer = $null

    $appIcon = $window.FindName('AppIcon')
    $iconPath = Join-Path (Split-Path $PSCommandPath -Parent) 'netsupp.ico'
    if (-not (Test-Path $iconPath) -and $Location) { $iconPath = Join-Path $Location 'netsupp.ico' }
    if (Test-Path $iconPath) {
        $bitmap = New-Object System.Windows.Media.Imaging.BitmapImage
        $bitmap.BeginInit()
        $bitmap.CacheOption = 'OnLoad'
        $bitmap.UriSource = New-Object System.Uri($iconPath)
        $bitmap.EndInit()
        $appIcon.Source = $bitmap
        $window.Icon = $bitmap
    }
    $window.FindName('ProductLine').Text = if ($Version) { "نسخهٔ $Version" } else { 'نسخهٔ نصب‌شده' }

    $titleBar = $window.FindName('TitleBar')
    $titleBar.Add_MouseLeftButtonDown({ param($sender, $event) if ($event.ButtonState -eq 'Pressed') { $window.DragMove() } })
    $window.FindName('CloseButton').Add_Click({ if (-not $script:busy) { $window.Close() } })
    $window.FindName('CancelButton').Add_Click({ if (-not $script:busy) { $window.Close() } })
    $window.FindName('DoneButton').Add_Click({ $window.Close() })
    $window.Add_Closing({
        if ($script:busy) {
            $_.Cancel = $true
        }
    })

    $window.FindName('RemoveButton').Add_Click({
        $script:busy = $true
        $window.FindName('ConfirmPanel').Visibility = 'Collapsed'
        $window.FindName('ProgressPanel').Visibility = 'Visible'
        $window.FindName('CancelButton').IsEnabled = $false
        $window.FindName('CloseButton').IsEnabled = $false
        $window.FindName('RemoveButton').IsEnabled = $false
        $removeData = [bool]$window.FindName('DataCheck').IsChecked
        $arguments = '/x "{0}" /qn REBOOT=ReallySuppress' -f $Code
        if ($removeData) { $arguments += ' REMOVEDATA=1' }
        try {
            $script:msi = Start-Process -FilePath 'msiexec.exe' -ArgumentList $arguments -PassThru
        } catch {
            $script:busy = $false
            $window.FindName('ProgressPanel').Visibility = 'Collapsed'
            $window.FindName('ResultPanel').Visibility = 'Visible'
            $window.FindName('ResultTitle').Text = 'حذف شروع نشد'
            $window.FindName('ResultText').Text = $_.Exception.Message
            $window.FindName('CancelButton').Visibility = 'Collapsed'
            $window.FindName('RemoveButton').Visibility = 'Collapsed'
            $window.FindName('DoneButton').Visibility = 'Visible'
            $window.FindName('DoneButton').IsEnabled = $true
            $window.FindName('CloseButton').IsEnabled = $true
            return
        }

        $script:timer = New-Object System.Windows.Threading.DispatcherTimer
        $script:timer.Interval = [TimeSpan]::FromMilliseconds(300)
        $script:timer.Add_Tick({
            if ($null -eq $script:msi) { return }
            if (-not $script:msi.HasExited) { return }
            $script:timer.Stop()
            $code = [int]$script:msi.ExitCode
            $script:exitCode = $code
            $script:busy = $false
            $window.FindName('ProgressPanel').Visibility = 'Collapsed'
            $window.FindName('ResultPanel').Visibility = 'Visible'
            $ok = $code -eq 0 -or $code -eq 1605 -or $code -eq 3010
            if ($ok) {
                $window.FindName('ResultTitle').Text = 'نتساپ کلاس حذف شد'
                $window.FindName('ResultText').Text = if ($code -eq 3010) {
                    'برنامه حذف شد. برای کامل‌شدن تغییرات، ویندوز به یک راه‌اندازی دوباره نیاز دارد.'
                } else {
                    'فایل‌ها، میان‌برها و تنظیمات نصب پاک شدند. اگر داده‌های محلی را انتخاب کرده بودید، آن‌ها هم حذف شدند.'
                }
            } else {
                $window.FindName('ResultTitle').Text = 'حذف کامل نشد'
                $window.FindName('ResultText').Text = "Windows Installer کد $code را برگرداند. برنامه هنوز روی این رایانه است؛ می‌توانید دوباره تلاش کنید."
            }
            $window.FindName('CancelButton').Visibility = 'Collapsed'
            $window.FindName('RemoveButton').Visibility = 'Collapsed'
            $window.FindName('DoneButton').Visibility = 'Visible'
            $window.FindName('DoneButton').IsEnabled = $true
            $window.FindName('CloseButton').IsEnabled = $true
        })
        $script:timer.Start()
    })

    [void]$window.ShowDialog()
    return $script:exitCode
}

$product = @(Find-Product) | Select-Object -First 1
if (-not $product) {
    if ($Quiet) {
        Write-Output 'NetSupp Classroom is not installed on this computer.'
    } else {
        Say 'NetSupp Classroom روی این رایانه نصب نیست.'
    }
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

if ($Quiet) {
    exit (Invoke-Remove $product.Code $false)
}

exit (Show-Uninstaller $product.Code $product.Version $product.Location)
