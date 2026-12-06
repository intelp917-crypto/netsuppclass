// The uninstaller that ships beside the programs. It is a real executable,
// not a PowerShell script: one file in the Start Menu, the same WPF window,
// and the same `-Quiet` contract for tools and tests.
//
// The window is loaded from an embedded XAML resource so the visual language
// stays editable beside this file. Windows Installer still owns the removal;
// this program only finds the product, asks for elevation when it belongs to
// every user, and passes the product code to msiexec.

using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using System.Security.Principal;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Markup;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using System.Xml;
using Microsoft.Win32;

[assembly: AssemblyTitle("NetSupp Classroom Uninstaller")]
[assembly: AssemblyProduct("NetSupp Classroom")]
[assembly: AssemblyCompany("National University of Skills, Karaj (Shahid Beheshti)")]
[assembly: AssemblyFileVersion("2.5.0.14")]
[assembly: AssemblyVersion("2.5.0.14")]

internal static class Program
{
    private const string ProductName = "NetSupp Classroom";

    [STAThread]
    private static int Main(string[] args)
    {
        bool quiet = false;
        foreach (string arg in args)
        {
            if (string.Equals(arg, "-Quiet", StringComparison.OrdinalIgnoreCase))
            {
                quiet = true;
            }
        }

        try
        {
            InstalledProduct product = FindProduct();
            if (product == null)
            {
                if (!quiet)
                {
                    MessageBox.Show(
                        "NetSupp Classroom روی این رایانه نصب نیست.",
                        ProductName,
                        MessageBoxButton.OK,
                        MessageBoxImage.Information);
                }
                return 0;
            }

            if (product.AllUsers && !IsAdministrator())
            {
                if (quiet)
                {
                    return 3;
                }
                return ElevateAndExit();
            }

            if (quiet)
            {
                return RemoveProduct(product.Code, false);
            }
            return ShowUninstaller(product);
        }
        catch (Exception error)
        {
            if (!quiet)
            {
                MessageBox.Show(
                    error.Message,
                    ProductName,
                    MessageBoxButton.OK,
                    MessageBoxImage.Error);
            }
            return 1;
        }
    }

    private static InstalledProduct FindProduct()
    {
        RegistryView[] views = new RegistryView[]
        {
            RegistryView.Registry64,
            RegistryView.Registry32
        };
        RegistryHive[] hives = new RegistryHive[]
        {
            RegistryHive.LocalMachine,
            RegistryHive.CurrentUser
        };
        foreach (RegistryHive hive in hives)
        {
            foreach (RegistryView view in views)
            {
                using (RegistryKey uninstall = RegistryKey.OpenBaseKey(hive, view)
                    .OpenSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall"))
                {
                    if (uninstall == null)
                    {
                        continue;
                    }
                    foreach (string child in uninstall.GetSubKeyNames())
                    {
                        using (RegistryKey entry = uninstall.OpenSubKey(child))
                        {
                            if (entry == null)
                            {
                                continue;
                            }
                            string display = entry.GetValue("DisplayName") as string;
                            if (!string.Equals(display, ProductName, StringComparison.Ordinal))
                            {
                                continue;
                            }
                            return new InstalledProduct
                            {
                                Code = child,
                                Version = entry.GetValue("DisplayVersion") as string,
                                Location = entry.GetValue("InstallLocation") as string,
                                AllUsers = IsMachineInstall()
                            };
                        }
                    }
                }
            }
        }
        return null;
    }

    private static bool IsMachineInstall()
    {
        RegistryView[] views = new RegistryView[]
        {
            RegistryView.Registry64,
            RegistryView.Registry32
        };
        foreach (RegistryView view in views)
        {
            using (RegistryKey marker = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, view)
                .OpenSubKey(@"Software\NetSupp\Installed"))
            {
                if (marker != null)
                {
                    return true;
                }
            }
        }
        return false;
    }

    private static bool IsAdministrator()
    {
        using (WindowsIdentity identity = WindowsIdentity.GetCurrent())
        {
            WindowsPrincipal principal = new WindowsPrincipal(identity);
            return principal.IsInRole(WindowsBuiltInRole.Administrator);
        }
    }

    private static int ElevateAndExit()
    {
        try
        {
            ProcessStartInfo start = new ProcessStartInfo();
            start.FileName = Process.GetCurrentProcess().MainModule.FileName;
            start.UseShellExecute = true;
            start.Verb = "runas";
            Process.Start(start);
            return 0;
        }
        catch (Win32Exception)
        {
            // The person declined the elevation prompt; nothing has changed.
            return 0;
        }
    }

    private static int RemoveProduct(string code, bool removeData)
    {
        ProcessStartInfo start = new ProcessStartInfo();
        start.FileName = "msiexec.exe";
        start.Arguments = "/x \"" + code + "\" /qn REBOOT=ReallySuppress"
            + (removeData ? " REMOVEDATA=1" : string.Empty);
        start.UseShellExecute = false;
        start.CreateNoWindow = true;
        using (Process process = Process.Start(start))
        {
            process.WaitForExit();
            return process.ExitCode;
        }
    }

    private static int ShowUninstaller(InstalledProduct product)
    {
        Window window;
        using (Stream xaml = Assembly.GetExecutingAssembly()
            .GetManifestResourceStream("NetSuppUninstall.xaml"))
        {
            if (xaml == null)
            {
                throw new InvalidOperationException("the uninstaller window is missing from this build");
            }
            using (XmlReader reader = XmlReader.Create(xaml))
            {
                window = (Window)XamlReader.Load(reader);
            }
        }

        BitmapFrame icon = LoadIcon();
        if (icon != null)
        {
            window.Icon = icon;
            Image appIcon = (Image)window.FindName("AppIcon");
            if (appIcon != null)
            {
                appIcon.Source = icon;
            }
        }

        TextBlock productLine = (TextBlock)window.FindName("ProductLine");
        productLine.Text = string.IsNullOrEmpty(product.Version)
            ? "نسخهٔ نصب‌شده"
            : "نسخهٔ " + product.Version;

        int exitCode = 0;
        bool busy = false;
        Process msi = null;
        DispatcherTimer timer = null;

        Border titleBar = (Border)window.FindName("TitleBar");
        titleBar.MouseLeftButtonDown += delegate(object sender, MouseButtonEventArgs e)
        {
            if (e.ButtonState == MouseButtonState.Pressed)
            {
                window.DragMove();
            }
        };

        Button closeButton = (Button)window.FindName("CloseButton");
        Button cancelButton = (Button)window.FindName("CancelButton");
        Button removeButton = (Button)window.FindName("RemoveButton");
        Button doneButton = (Button)window.FindName("DoneButton");
        StackPanel confirm = (StackPanel)window.FindName("ConfirmPanel");
        StackPanel progress = (StackPanel)window.FindName("ProgressPanel");
        StackPanel result = (StackPanel)window.FindName("ResultPanel");
        CheckBox dataCheck = (CheckBox)window.FindName("DataCheck");
        TextBlock resultTitle = (TextBlock)window.FindName("ResultTitle");
        TextBlock resultText = (TextBlock)window.FindName("ResultText");

        closeButton.Click += delegate
        {
            if (!busy)
            {
                window.Close();
            }
        };
        cancelButton.Click += delegate
        {
            if (!busy)
            {
                window.Close();
            }
        };
        doneButton.Click += delegate { window.Close(); };
        window.Closing += delegate(object sender, CancelEventArgs e)
        {
            if (busy)
            {
                e.Cancel = true;
            }
        };

        removeButton.Click += delegate
        {
            if (busy)
            {
                return;
            }
            busy = true;
            confirm.Visibility = Visibility.Collapsed;
            progress.Visibility = Visibility.Visible;
            cancelButton.IsEnabled = false;
            closeButton.IsEnabled = false;
            removeButton.IsEnabled = false;

            try
            {
                ProcessStartInfo start = new ProcessStartInfo();
                start.FileName = "msiexec.exe";
                start.Arguments = "/x \"" + product.Code + "\" /qn REBOOT=ReallySuppress"
                    + (dataCheck.IsChecked == true ? " REMOVEDATA=1" : string.Empty);
                start.UseShellExecute = false;
                start.CreateNoWindow = true;
                msi = Process.Start(start);
            }
            catch (Exception error)
            {
                busy = false;
                progress.Visibility = Visibility.Collapsed;
                result.Visibility = Visibility.Visible;
                resultTitle.Text = "حذف شروع نشد";
                resultText.Text = error.Message;
                cancelButton.Visibility = Visibility.Collapsed;
                removeButton.Visibility = Visibility.Collapsed;
                doneButton.Visibility = Visibility.Visible;
                doneButton.IsEnabled = true;
                closeButton.IsEnabled = true;
                return;
            }

            timer = new DispatcherTimer();
            timer.Interval = TimeSpan.FromMilliseconds(300);
            timer.Tick += delegate
            {
                if (msi == null || !msi.HasExited)
                {
                    return;
                }
                timer.Stop();
                int code = msi.ExitCode;
                exitCode = code;
                busy = false;
                progress.Visibility = Visibility.Collapsed;
                result.Visibility = Visibility.Visible;
                bool ok = code == 0 || code == 1605 || code == 3010;
                if (ok)
                {
                    resultTitle.Text = "نتساپ کلاس حذف شد";
                    resultText.Text = code == 3010
                        ? "برنامه حذف شد. برای کامل‌شدن تغییرات، ویندوز به یک راه‌اندازی دوباره نیاز دارد."
                        : "فایل‌ها، میان‌برها و تنظیمات نصب پاک شدند. اگر داده‌های محلی را انتخاب کرده بودید، آن‌ها هم حذف شدند.";
                }
                else
                {
                    resultTitle.Text = "حذف کامل نشد";
                    resultText.Text = "Windows Installer کد " + code
                        + " را برگرداند. برنامه هنوز روی این رایانه است؛ می‌توانید دوباره تلاش کنید.";
                }
                cancelButton.Visibility = Visibility.Collapsed;
                removeButton.Visibility = Visibility.Collapsed;
                doneButton.Visibility = Visibility.Visible;
                doneButton.IsEnabled = true;
                closeButton.IsEnabled = true;
            };
            timer.Start();
        };

        window.ShowDialog();
        return exitCode;
    }

    private static BitmapFrame LoadIcon()
    {
        using (Stream icon = Assembly.GetExecutingAssembly()
            .GetManifestResourceStream("NetSupp.ico"))
        {
            if (icon == null)
            {
                return null;
            }
            BitmapDecoder decoder = BitmapDecoder.Create(
                icon,
                BitmapCreateOptions.PreservePixelFormat,
                BitmapCacheOption.OnLoad);
            return decoder.Frames[0];
        }
    }

    private sealed class InstalledProduct
    {
        public string Code;
        public string Version;
        public string Location;
        public bool AllUsers;
    }
}
