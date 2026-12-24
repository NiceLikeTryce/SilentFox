using Microsoft.Win32;
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Setup : Form
{
    private const string AppVersion = "0.2.0";
    private readonly Label status = new Label { AutoSize = true, MaximumSize = new Size(410, 0) };
    private readonly CheckBox desktopShortcut = new CheckBox {
        Text = "Create a Desktop shortcut", Checked = true, AutoSize = true,
        ForeColor = Color.FromArgb(236, 238, 244), Margin = new Padding(3, 10, 3, 6)
    };
    private readonly Button installBtn = new Button {
        Text = "Install SilentFox", AutoSize = true, FlatStyle = FlatStyle.Flat,
        BackColor = Color.FromArgb(36, 136, 255), ForeColor = Color.White,
        Padding = new Padding(14, 6, 14, 6), Font = new Font("Segoe UI", 10, FontStyle.Bold)
    };
    private readonly Button cancelBtn = new Button {
        Text = "Cancel", AutoSize = true, FlatStyle = FlatStyle.Flat,
        BackColor = Color.FromArgb(36, 40, 54), ForeColor = Color.FromArgb(224, 228, 240),
        Padding = new Padding(12, 6, 12, 6), Font = new Font("Segoe UI", 10)
    };
    private bool installing;
    private bool installed;

    [STAThread]
    private static int Main()
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        using (var setup = new Setup())
        {
            Application.Run(setup);
            return setup.installed ? 0 : 1;
        }
    }

    private Setup()
    {
        Text = "SilentFox Setup";
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        BackColor = Color.FromArgb(16, 18, 26);
        ForeColor = Color.FromArgb(238, 242, 250);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        AutoScaleMode = AutoScaleMode.Dpi;
        MaximizeBox = false;
        MinimizeBox = false;
        AutoSize = true;
        AutoSizeMode = AutoSizeMode.GrowAndShrink;
        Padding = new Padding(26);

        installBtn.FlatAppearance.BorderSize = 0;
        cancelBtn.FlatAppearance.BorderColor = Color.FromArgb(62, 68, 88);

        var body = new FlowLayoutPanel {
            Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, WrapContents = false,
            AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink, BackColor = Color.Transparent
        };
        body.Controls.Add(new Label {
            Text = "Install SilentFox " + AppVersion, AutoSize = true,
            Font = new Font("Segoe UI", 16, FontStyle.Bold), ForeColor = Color.White
        });
        body.Controls.Add(new Label {
            AutoSize = true, MaximumSize = new Size(410, 0), Margin = new Padding(3, 8, 3, 6),
            ForeColor = Color.FromArgb(172, 180, 202), Font = new Font("Segoe UI", 9.5f),
            Text = "Fast, private, lightweight browsing. Existing bookmarks and settings are automatically preserved when updating."
        });
        body.Controls.Add(desktopShortcut);

        var buttons = new FlowLayoutPanel {
            AutoSize = true, WrapContents = false, Margin = new Padding(0, 12, 0, 0)
        };
        buttons.Controls.Add(installBtn);
        buttons.Controls.Add(cancelBtn);
        body.Controls.Add(buttons);

        status.Margin = new Padding(3, 12, 3, 3);
        status.ForeColor = Color.FromArgb(116, 224, 255);
        body.Controls.Add(status);
        Controls.Add(body);

        installBtn.Click += async delegate { await RunInstall(); };
        cancelBtn.Click += delegate { Close(); };
        FormClosing += delegate(object sender, FormClosingEventArgs args) { args.Cancel = installing; };
    }

    private async Task RunInstall()
    {
        installing = true;
        installBtn.Enabled = cancelBtn.Enabled = desktopShortcut.Enabled = false;
        status.Text = "Installing SilentFox…";
        string dir = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "SilentFox");
        bool makeDesktop = desktopShortcut.Checked;
        string exePath = Path.Combine(dir, "SilentFox.exe");

        try
        {
            await Task.Run(() => {
                foreach (var p in Process.GetProcessesByName("SilentFox"))
                {
                    try
                    {
                        if (string.Equals(p.MainModule.FileName, exePath, StringComparison.OrdinalIgnoreCase))
                        {
                            p.Kill();
                            p.WaitForExit(3000);
                        }
                    }
                    catch { }
                }
                Directory.CreateDirectory(dir);
                string veDir = Path.Combine(dir, @"runtime\browser\VisualElements");
                Directory.CreateDirectory(veDir);

                Extract("SilentFox.exe", exePath);
                Extract("silentfox.ico", Path.Combine(dir, "silentfox.ico"));
                Extract("SilentFox.VisualElementsManifest.xml", Path.Combine(dir, "SilentFox.VisualElementsManifest.xml"));
                Extract("VisualElements_150.png", Path.Combine(veDir, "VisualElements_150.png"));
                Extract("VisualElements_70.png", Path.Combine(veDir, "VisualElements_70.png"));

                CreateShortcut(
                    Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.Programs), "SilentFox.lnk"),
                    exePath, dir);
                if (makeDesktop)
                {
                    CreateShortcut(
                        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.DesktopDirectory), "SilentFox.lnk"),
                        exePath, dir);
                }
                RegisterApp(dir, exePath);
            });
            installed = true;
            status.Text = "Installed! Launching SilentFox…";
            Process.Start(new ProcessStartInfo(exePath) { WorkingDirectory = dir, UseShellExecute = true });
            Close();
        }
        catch (Exception err)
        {
            status.Text = "Install error: " + err.Message;
        }
        finally
        {
            installing = false;
            installBtn.Enabled = cancelBtn.Enabled = desktopShortcut.Enabled = true;
        }
    }

    private static void Extract(string resourceName, string targetPath)
    {
        string temp = targetPath + ".tmp";
        using (var src = Assembly.GetExecutingAssembly().GetManifestResourceStream(resourceName))
        {
            if (src == null) throw new InvalidOperationException("Missing installer resource: " + resourceName);
            using (var dst = File.Create(temp))
                src.CopyTo(dst);
        }
        if (File.Exists(targetPath)) File.Delete(targetPath);
        File.Move(temp, targetPath);
    }

    private static void CreateShortcut(string shortcutPath, string exePath, string workDir)
    {
        Type shellType = Type.GetTypeFromProgID("WScript.Shell");
        object shell = Activator.CreateInstance(shellType);
        try
        {
            object lnk = shellType.InvokeMember("CreateShortcut", BindingFlags.InvokeMethod, null, shell, new object[] { shortcutPath });
            Type lnkType = lnk.GetType();
            lnkType.InvokeMember("TargetPath", BindingFlags.SetProperty, null, lnk, new object[] { exePath });
            lnkType.InvokeMember("WorkingDirectory", BindingFlags.SetProperty, null, lnk, new object[] { workDir });
            lnkType.InvokeMember("IconLocation", BindingFlags.SetProperty, null, lnk, new object[] { exePath + ",0" });
            lnkType.InvokeMember("Save", BindingFlags.InvokeMethod, null, lnk, null);
        }
        finally
        {
            if (Marshal.IsComObject(shell)) Marshal.FinalReleaseComObject(shell);
        }
    }

    private static void RegisterApp(string dir, string exePath)
    {
        using (var key = Registry.CurrentUser.CreateSubKey(@"Software\Microsoft\Windows\CurrentVersion\Uninstall\SilentFox"))
        {
            if (key == null) return;
            key.SetValue("DisplayName", "SilentFox");
            key.SetValue("DisplayVersion", AppVersion);
            key.SetValue("Publisher", "SilentFox");
            key.SetValue("DisplayIcon", exePath + ",0");
            key.SetValue("InstallLocation", dir);
            key.SetValue("NoModify", 1, RegistryValueKind.DWord);
            key.SetValue("NoRepair", 1, RegistryValueKind.DWord);
        }
    }
}
