using Microsoft.Win32;
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Linq;
using System.Net;
using System.Net.NetworkInformation;
using System.Reflection;
using System.Security.Cryptography;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

internal static class Installation
{
    private const string WarpDownload =
        "https://downloads.cloudflareclient.com/v1/download/windows/version/2026.8.2115.0";
    private const string WarpHash = "AB3138DBEBDF132AF076B5EBCB25B42345D29258ACB76267C3BD1F8CFEA57A53";
    private const string WarpTransform = "Cloudflare-WARP-NoStartup.mst";
    private const string StartupKey = @"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    private const string WarpStartupEntry = "CloudflareWARP";
    private const string WebView2Key =
        @"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";

    internal static string Install(string destination, bool withWarp, IProgress<string> progress)
    {
        return WithSetupLock(destination, work => {
            EnsureWebView2(work, progress);
            string endpoint = withWarp ? EnsureWarp(work, progress) : null;
            progress.Report("Installing SilentFox…");
            InstallFile(destination, "SilentFoxVPNSetup.exe");
            string browser = InstallFile(destination, "SilentFox.exe");
            SaveProxySelection(destination, endpoint);
            return browser;
        });
    }

    internal static void InstallVpn(string destination, IProgress<string> progress)
    {
        if (!File.Exists(Path.Combine(destination, "SilentFox.exe")))
            throw new InvalidOperationException("Run VPN setup from SilentFox Settings.");
        WithSetupLock(destination, work => {
            SaveProxySelection(destination, EnsureWarp(work, progress));
            return true;
        });
    }

    private static T WithSetupLock<T>(string destination, Func<string, T> action)
    {
        string work = Path.Combine(Path.GetTempPath(), "SilentFoxSetup-" + Guid.NewGuid().ToString("N"));
        Directory.CreateDirectory(destination);
        Directory.CreateDirectory(work);
        try
        {
            using (var installLock = new FileStream(Path.Combine(destination, ".setup.lock"),
                FileMode.OpenOrCreate, FileAccess.Write, FileShare.None, 1, FileOptions.DeleteOnClose))
            {
                return action(work);
            }
        }
        finally
        {
            foreach (string file in new[] { "Cloudflare-WARP.msi", WarpTransform, "MicrosoftEdgeWebView2Setup.exe" })
                TryDelete(Path.Combine(work, file));
            try { Directory.Delete(work); }
            catch (IOException) { }
            catch (UnauthorizedAccessException) { }
        }
    }

    private static void EnsureWebView2(string work, IProgress<string> progress)
    {
        if (HasWebView2())
            return;
        progress.Report("Installing Microsoft Edge WebView2…");
        string path = Path.Combine(work, "MicrosoftEdgeWebView2Setup.exe");
        Extract("MicrosoftEdgeWebView2Setup.exe", path);
        int exit = RunInstaller(path, "/silent /install", false);
        if (exit != 0 || !HasWebView2())
            throw new InvalidOperationException("WebView2 installation failed. Windows installer result " + exit + ".");
    }

    private static bool HasWebView2()
    {
        foreach (var hive in new[] { RegistryHive.LocalMachine, RegistryHive.CurrentUser })
        {
            using (var registry = RegistryKey.OpenBaseKey(hive, RegistryView.Registry32))
            using (var key = registry.OpenSubKey(WebView2Key))
            {
                Version version;
                if (key != null && Version.TryParse(key.GetValue("pv") as string, out version)
                    && version.Major > 0)
                    return true;
            }
        }
        return false;
    }

    private static string EnsureWarp(string work, IProgress<string> progress)
    {
        string cli = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles),
            @"Cloudflare\Cloudflare WARP\warp-cli.exe");
        bool installed = File.Exists(cli);
        if (installed)
            RejectManagedWarp(cli, ReadWarp(cli, "status"));
        DisableWarpUpdatePrompts();

        if (!installed)
        {
            progress.Report("Downloading Cloudflare WARP…");
            string package = Path.Combine(work, "Cloudflare-WARP.msi");
            using (var download = new WebClient())
                download.DownloadFile(WarpDownload, package);
            using (var lockedFile = new FileStream(package, FileMode.Open, FileAccess.Read, FileShare.Read))
            using (var sha = SHA256.Create())
            {
                string actual = BitConverter.ToString(sha.ComputeHash(lockedFile)).Replace("-", "");
                if (actual != WarpHash)
                    throw new InvalidOperationException("The Cloudflare installer checksum did not match.");

                progress.Report("Installing Cloudflare WARP…");
                string msiexec = Path.Combine(Environment.SystemDirectory, "msiexec.exe");
                string transform = Path.Combine(work, WarpTransform);
                Extract(WarpTransform, transform);
                int exit;
                using (var lockedTransform = new FileStream(transform, FileMode.Open, FileAccess.Read, FileShare.Read))
                {
                    exit = RunInstaller(msiexec, "/i \"" + package + "\" /qn /norestart TRANSFORMS=\""
                        + transform + "\" TRANSFORMSSECURE=1", true);
                }
                if (exit == 3010 || exit == 1641)
                    throw new InvalidOperationException("Restart Windows and run SilentFox Setup again to finish WARP.");
                if (exit != 0 || !File.Exists(cli))
                    throw new InvalidOperationException("WARP installation failed. Windows installer result " + exit + ".");
            }
        }

        progress.Report("Configuring the WARP local proxy…");
        var status = ReadWarp(cli, "status");
        var reason = Field(status, "reason") as Dictionary<string, object>;
        bool unregistered = reason != null && reason.ContainsKey("RegistrationMissing");
        RejectManagedWarp(cli, status);
        DisableWarpGuiStartup(Path.Combine(Path.GetDirectoryName(cli), "Cloudflare WARP.exe"));

        var settings = WarpSettings(cli);
        var policyWait = Stopwatch.StartNew();
        while (!Equals(Field(settings, "allow_updates"), false) && policyWait.Elapsed < TimeSpan.FromSeconds(15))
        {
            Thread.Sleep(500);
            settings = WarpSettings(cli);
        }
        if (!Equals(Field(settings, "allow_updates"), false))
            throw new InvalidOperationException("Cloudflare did not apply the manual update policy.");

        if (Field(settings, "operation_mode") as string != "proxy")
        {
            int freePort = AvailablePort();
            if (!unregistered && Field(status, "status") as string != "Disconnected")
                RunWarp(cli, "disconnect");
            RunWarp(cli, "mode proxy");
            RunWarp(cli, "proxy port " + freePort);
        }
        if (unregistered)
            RunWarp(cli, "registration new");

        int port = ProxyPort(WarpSettings(cli));
        if (Field(ReadWarp(cli, "status"), "status") as string != "Connected")
            RunWarp(cli, "connect");
        string endpoint = "http://127.0.0.1:" + port;

        progress.Report("Checking the WARP connection…");
        var deadline = Stopwatch.StartNew();
        do
        {
            if (Field(ReadWarp(cli, "status"), "status") as string == "Connected"
                && ProxyPort(WarpSettings(cli)) == port && RoutedThroughWarp(endpoint))
                return endpoint;
            Thread.Sleep(900);
        } while (deadline.Elapsed < TimeSpan.FromSeconds(45));
        throw new InvalidOperationException("The WARP local proxy could not connect. Check your connection and retry.");
    }

    private static void RejectManagedWarp(string cli, Dictionary<string, object> status)
    {
        var reason = Field(status, "reason") as Dictionary<string, object>;
        if ((reason == null || !reason.ContainsKey("RegistrationMissing"))
            && Equals(Field(ReadWarp(cli, "registration show"), "managed"), true))
            throw new InvalidOperationException("This PC uses a managed WARP profile. Choose Install browser only.");
    }

    private static void DisableWarpUpdatePrompts()
    {
        // Cloudflare watches this machine-wide policy file, including after manual upgrades.
        const string script = @"
$ErrorActionPreference = 'Stop'
$folder = Join-Path ([Environment]::GetFolderPath('CommonApplicationData')) 'Cloudflare'
[IO.Directory]::CreateDirectory($folder) | Out-Null
$path = Join-Path $folder 'mdm.xml'
$xml = New-Object System.Xml.XmlDocument
if ([IO.File]::Exists($path)) {
    $xml.Load($path)
} else {
    $xml.LoadXml('<dict/>')
}
$dict = $xml.SelectSingleNode('/dict | /plist/dict')
if ($null -eq $dict) { throw 'Unexpected Cloudflare policy format.' }
$keys = $dict.SelectNodes('key[. = ""allow_updates""]')
if ($keys.Count -gt 1) { throw 'Duplicate Cloudflare update policy.' }
$value = $xml.CreateElement('false')
if ($keys.Count -eq 1) {
    $current = $keys[0].SelectSingleNode('following-sibling::*[1]')
    if ($null -eq $current -or $current.Name -eq 'key') { throw 'Missing Cloudflare policy value.' }
    if ($current.Name -eq 'false') { exit 0 }
    $null = $dict.ReplaceChild($value, $current)
} else {
    $key = $xml.CreateElement('key')
    $key.InnerText = 'allow_updates'
    $null = $dict.AppendChild($key)
    $null = $dict.AppendChild($value)
}
$stage = Join-Path $folder ([Guid]::NewGuid().ToString('N') + '.tmp')
try {
    $xml.Save($stage)
    if ([IO.File]::Exists($path)) {
        [IO.File]::Replace($stage, $path, [NullString]::Value)
    } else {
        [IO.File]::Move($stage, $path)
    }
} finally {
    [IO.File]::Delete($stage)
}
";
        string powershell = Path.Combine(Environment.SystemDirectory, @"WindowsPowerShell\v1.0\powershell.exe");
        string command = Convert.ToBase64String(Encoding.Unicode.GetBytes(script));
        if (RunInstaller(powershell, "-NoProfile -NonInteractive -EncodedCommand " + command, true) != 0)
            throw new InvalidOperationException("Setup could not disable automatic Cloudflare updates.");
    }

    private static bool HasWarpGuiStartup(string gui)
    {
        using (var machine = RegistryKey.OpenBaseKey(RegistryHive.LocalMachine, RegistryView.Registry64))
        using (var key = machine.OpenSubKey(StartupKey))
        {
            string value = key == null ? null : key.GetValue(WarpStartupEntry) as string;
            return value != null && string.Equals(value.Trim().Trim('"'), gui, StringComparison.OrdinalIgnoreCase);
        }
    }

    private static void DisableWarpGuiStartup(string gui)
    {
        if (!HasWarpGuiStartup(gui))
            return;
        string reg = Path.Combine(Environment.SystemDirectory, "reg.exe");
        RunInstaller(reg, "delete \"HKLM\\" + StartupKey + "\" /v " + WarpStartupEntry + " /f /reg:64", true);
        if (HasWarpGuiStartup(gui))
            throw new InvalidOperationException("Setup could not turn off the Cloudflare window at Windows sign-in.");
    }

    private static int AvailablePort()
    {
        var used = IPGlobalProperties.GetIPGlobalProperties().GetActiveTcpListeners();
        for (int port = 40000; port < 40020; port++)
        {
            if (!used.Any(listener => listener.Port == port))
                return port;
        }
        throw new InvalidOperationException("The WARP proxy ports are in use.");
    }

    private static object Field(Dictionary<string, object> source, string name)
    {
        object value;
        return source.TryGetValue(name, out value) ? value : null;
    }

    private static Dictionary<string, object> WarpSettings(string cli)
    {
        var settings = Field(ReadWarp(cli, "settings"), "settings") as Dictionary<string, object>;
        if (settings == null)
            throw new InvalidOperationException("WARP settings are unavailable. Check the installed client and retry.");
        return settings;
    }

    private static int ProxyPort(Dictionary<string, object> settings)
    {
        int port;
        if (Field(settings, "operation_mode") as string != "proxy"
            || !int.TryParse(Convert.ToString(Field(settings, "proxy_port")), out port)
            || port < 1 || port > 65535)
            throw new InvalidOperationException("WARP did not select a valid Local proxy port.");
        return port;
    }

    private static Dictionary<string, object> ReadWarp(string cli, string arguments)
    {
        return new JavaScriptSerializer().Deserialize<Dictionary<string, object>>(
            RunWarp(cli, "-j " + arguments));
    }

    private static string RunWarp(string cli, string arguments)
    {
        using (var client = Process.Start(new ProcessStartInfo(cli, "--accept-tos " + arguments) {
            UseShellExecute = false, CreateNoWindow = true,
            RedirectStandardOutput = true, RedirectStandardError = true
        }))
        {
            var output = client.StandardOutput.ReadToEndAsync();
            var errors = client.StandardError.ReadToEndAsync();
            if (!client.WaitForExit(20000))
            {
                try { client.Kill(); }
                catch (InvalidOperationException) { }
                throw new InvalidOperationException("The WARP client did not respond. Retry setup.");
            }
            if (client.ExitCode != 0)
                throw new InvalidOperationException("WARP could not complete " + arguments.TrimStart('-', 'j', ' ') + ". Check the WARP client and retry.");
            errors.GetAwaiter().GetResult();
            return output.GetAwaiter().GetResult();
        }
    }

    private static bool RoutedThroughWarp(string endpoint)
    {
        try
        {
            var request = (HttpWebRequest)WebRequest.Create("https://www.cloudflare.com/cdn-cgi/trace");
            request.Proxy = new WebProxy(endpoint);
            request.AllowAutoRedirect = false;
            request.Timeout = request.ReadWriteTimeout = 6500;
            using (var response = (HttpWebResponse)request.GetResponse())
            using (var reader = new StreamReader(response.GetResponseStream()))
            {
                if (response.StatusCode != HttpStatusCode.OK)
                    return false;
                for (int i = 0; i < 32; i++)
                {
                    string line = reader.ReadLine();
                    if (line == null)
                        break;
                    if (line == "warp=on" || line == "warp=plus")
                        return true;
                }
            }
        }
        catch (WebException) { }
        catch (IOException) { }
        return false;
    }

    private static int RunInstaller(string path, string arguments, bool elevated)
    {
        using (var process = Process.Start(new ProcessStartInfo(path, arguments) {
            UseShellExecute = elevated, Verb = elevated ? "runas" : "",
            CreateNoWindow = !elevated, WindowStyle = ProcessWindowStyle.Hidden
        }))
        {
            process.WaitForExit();
            return process.ExitCode;
        }
    }

    private static void SaveProxySelection(string destination, string endpoint)
    {
        string path = Path.Combine(destination, "silentfox-proxy.json");
        var json = new JavaScriptSerializer();
        var current = endpoint != null && File.Exists(path)
            ? json.Deserialize<Dictionary<string, object>>(File.ReadAllText(path))
            : null;
        if (endpoint != null && current != null && Equals(Field(current, "endpoint"), endpoint)
            && !Equals(Field(current, "toolbar_available"), false))
            return;
        string stage = path + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            string config = json.Serialize(new { endpoint, enabled = false, toolbar_available = endpoint != null });
            File.WriteAllText(stage, config, new UTF8Encoding(false));
            if (File.Exists(path))
                File.Replace(stage, path, null);
            else
                File.Move(stage, path);
        }
        finally { TryDelete(stage); }
    }

    private static string InstallFile(string destination, string name)
    {
        string executable = Path.Combine(destination, name);
        string temporary = executable + "." + Guid.NewGuid().ToString("N") + ".tmp";
        try
        {
            Extract(name, temporary);
            if (File.Exists(executable))
                File.Replace(temporary, executable, null);
            else
                File.Move(temporary, executable);
            return executable;
        }
        finally { TryDelete(temporary); }
    }

    private static void Extract(string resource, string path)
    {
        using (var source = Assembly.GetExecutingAssembly().GetManifestResourceStream(resource))
        using (var target = new FileStream(path, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            source.CopyTo(target);
    }

    private static void TryDelete(string path)
    {
        try { File.Delete(path); }
        catch (IOException) { }
        catch (UnauthorizedAccessException) { }
    }
}
