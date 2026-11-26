using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Threading.Tasks;
using System.Windows.Forms;

internal sealed class Setup : Form
{
    private readonly Label status = new Label { AutoSize = true, MaximumSize = new Size(410, 0) };
    private readonly Button full = new Button { Text = "Install with WARP (1-Click VPN)", AutoSize = true };
    private readonly Button browser = new Button { Text = "Install browser only", AutoSize = true };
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
#if VPN_ONLY
        Text = "SilentFox VPN Setup";
#else
        Text = "SilentFox Setup";
#endif
        Icon = Icon.ExtractAssociatedIcon(Application.ExecutablePath);
        StartPosition = FormStartPosition.CenterScreen;
        FormBorderStyle = FormBorderStyle.FixedDialog;
        AutoScaleMode = AutoScaleMode.Dpi;
        MaximizeBox = false;
        MinimizeBox = false;
        AutoSize = true;
        AutoSizeMode = AutoSizeMode.GrowAndShrink;
        Padding = new Padding(22);

        var body = new FlowLayoutPanel {
            Dock = DockStyle.Fill, FlowDirection = FlowDirection.TopDown, WrapContents = false,
            AutoSize = true, AutoSizeMode = AutoSizeMode.GrowAndShrink
        };
        body.Controls.Add(new Label {
#if VPN_ONLY
            Text = "Install 1-Click VPN", AutoSize = true, Font = new Font("Segoe UI", 16)
#else
            Text = "Install SilentFox", AutoSize = true, Font = new Font("Segoe UI", 16)
#endif
        });
        body.Controls.Add(new Label {
            AutoSize = true, MaximumSize = new Size(410, 0),
            Text = "Install with WARP to use the VPN button on first launch. Setup switches personal WARP connections to Local proxy mode for browser traffic. Windows may ask for administrator approval."
        });
        body.Controls.Add(new Label {
            Text = "Selecting Install with WARP (1-Click VPN) accepts Cloudflare’s terms and privacy policy.",
            AutoSize = true, MaximumSize = new Size(410, 0), Margin = new Padding(3, 11, 3, 3)
        });
        var terms = new LinkLabel { Text = "Cloudflare WARP terms and privacy policy", AutoSize = true };
        terms.LinkClicked += delegate {
            Process.Start("https://developers.cloudflare.com/warp-client/legal/");
        };
        body.Controls.Add(terms);
        var buttons = new FlowLayoutPanel {
            AutoSize = true, WrapContents = false, Margin = new Padding(0, 12, 0, 0)
        };
        buttons.Controls.Add(full);
#if VPN_ONLY
        browser.Text = "Cancel";
#endif
        buttons.Controls.Add(browser);
        body.Controls.Add(buttons);
        status.Margin = new Padding(3, 12, 3, 3);
        body.Controls.Add(status);
        Controls.Add(body);

        full.Click += async delegate { await Install(true); };
#if VPN_ONLY
        browser.Click += delegate { Close(); };
#else
        browser.Click += async delegate { await Install(false); };
#endif
        FormClosing += delegate(object sender, FormClosingEventArgs args) {
            args.Cancel = installing;
        };
    }

    private async Task Install(bool warp)
    {
        installing = true;
        full.Enabled = browser.Enabled = false;
        status.Text = "Preparing installation…";
        var progress = new Progress<string>(message => status.Text = message);
#if VPN_ONLY
        string directory = Path.GetDirectoryName(Application.ExecutablePath);
#else
        string directory = Path.Combine(
            Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "SilentFox");
        string executable;
#endif
        try
        {
#if VPN_ONLY
            await Task.Run(() => Installation.InstallVpn(directory, progress));
#else
            executable = await Task.Run(() => Installation.Install(directory, warp, progress));
            CreateShortcut(executable);
#endif
            installed = true;
        }
        catch (Win32Exception error)
        {
            status.Text = error.NativeErrorCode == 1223
                ? "Windows approval was canceled. Choose an installation option to retry."
                : error.Message;
            return;
        }
        catch (Exception error)
        {
            status.Text = error.Message;
            return;
        }
        finally
        {
            installing = false;
            full.Enabled = browser.Enabled = true;
        }

#if VPN_ONLY
        Close();
#else
        try
        {
            Process.Start(new ProcessStartInfo(executable) {
                WorkingDirectory = directory, UseShellExecute = true
            });
            Close();
        }
        catch (Win32Exception error)
        {
            status.Text = "SilentFox is installed. Open it from Start. " + error.Message;
        }
#endif
    }

    private static void CreateShortcut(string executable)
    {
        var programs = Environment.GetFolderPath(Environment.SpecialFolder.Programs);
        Directory.CreateDirectory(programs);
        dynamic shell = Activator.CreateInstance(Type.GetTypeFromProgID("WScript.Shell"));
        dynamic shortcut = shell.CreateShortcut(Path.Combine(programs, "SilentFox.lnk"));
        shortcut.TargetPath = executable;
        shortcut.WorkingDirectory = Path.GetDirectoryName(executable);
        shortcut.Description = "Open SilentFox";
        shortcut.Save();
    }
}
