# SilentFox

SilentFox is a lightweight Rust browser for Windows with a Firefox-inspired interface. It uses the system WebView2 runtime for regular tabs and has a built-in reader for simpler pages.

Run **SilentFoxSetup.exe** on Windows x64 and choose **Install with WARP (1-Click VPN)** (OPTIONAL). Setup installs any missing dependencies, prepares WARP Local proxy mode, adds SilentFox to Start, and opens it. Select **VPN** beside the extension button to open a separate VPN window. If you choose **Install browser only**, add the button later from **Settings → Privacy & Security → Install 1-Click VPN**. The portable **SilentFox.exe** is also available.

Cloudflare update pop-ups are disabled by VPN setup. To update WARP manually, run the latest Windows MSI from [Cloudflare's downloads page](https://developers.cloudflare.com/cloudflare-one/team-and-resources/devices/cloudflare-one-client/download/). Existing SilentFox users can rerun the updated installer with WARP to apply this setting.

Open **My extensions** to install the best verified build available for SilentFox. Browse the Firefox Addons catalog, select **Add to SilentFox**, and review the chosen build and permissions. Your profile lives beside the native executable. See [SilentFox](native/README.md) for build instructions and supported features.
