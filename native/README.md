# SilentFox

## Browser proxy

The **VPN** toolbar button opens a new SilentFox process through the configured proxy. Only windows and tabs in that process use the proxy. Its button is green and closes the VPN window when clicked. Use **Settings → Privacy & Security → VPN toolbar button** to show or hide it. **Configure browser proxy** accepts a trusted HTTP or HTTPS CONNECT endpoint. Distributors can provide `silentfox-proxy.json` beside the executable with `{"endpoint":"https://proxy.example:8443","enabled":false}`.

Choose **Install with WARP (1-Click VPN)** in **SilentFoxSetup.exe** to add WARP during installation. You can review Cloudflare's terms in setup. Setup uses Local proxy mode for personal WARP accounts and verifies the connection before launching SilentFox. The toggle is visible and starts off. If you choose **Install browser only**, add the toggle later from **Settings → Privacy & Security → Install 1-Click VPN**.

To produce the Windows x64 setup executable, build the native browser in release mode and run `installer/Build-Installer.ps1` from the repository root. The script writes `target/installer/SilentFoxSetup.exe` with SilentFox and Microsoft's signed WebView2 bootstrapper. Setup downloads the Cloudflare MSI from Cloudflare when needed and checks it against the pinned SHA-256.

The portable browser can also detect an existing personal WARP connection in **Local proxy** mode. With no proxy address configured, the **VPN** button saves the detected loopback port.

For a single-executable release, set `SILENTFOX_RELEASE_PROXY_URL` to the authorized HTTPS CONNECT relay when running `cargo build --release --locked`. A fresh installation starts with the proxy off and can enable it straight from the toolbar. Saved proxy settings take precedence. The compiled address is public information, so keep credentials and enrollment secrets out of it.

VPN windows open to a fresh tab and keep their own WebView2 cookies and site sessions under `silentfox-vpn-web-profile`. Bookmarks, settings, and local browsing history are shared with regular windows. The lightweight external video player is unavailable in VPN windows.

The address bar defaults to HTTPS. Enter an explicit `http://` address to access an unencrypted page. SilentFox asks for confirmation before sending the request, including when a site redirects to HTTP. The lightweight reader uses HTTPS.

**SilentFox Suggest** combines open tabs, bookmarks, browsing history, past searches and shortcuts in the address dropdown. Results come from local browser data. Toggle it in **Settings → Search**.

Normal web tabs embed the installed Microsoft Edge WebView2 runtime inside the Rust window. Pages run their own HTML, CSS, JavaScript, media and sign-in flows. Each open site tab has a live web view. Tabs share one environment and a private SilentFox-specific profile at `silentfox-web-profile` beside the executable. Site cookies and logins can persist there. Hidden tabs request a lower memory budget. Closing the last web tab releases the controllers and the environment.

The start page, bookmarks and extension catalog use the native UI. The browser menu also opens the current address in a lightweight reader tab. The reader uses the original Rust engine and the limitations described below.

## History, shortcuts and passwords

**History** and `about:history` open a searchable library with date groups. Regular windows keep history locally. **Open previous windows and tabs** in General restores the last checkpoint after a restart or crash. Inactive restored tabs load only when selected. Private windows keep their history and tabs in memory.

**Keyboard shortcuts** in General or `about:keyboard` lets you reassign or clear browser commands. The editor can capture a key combination, and **Restore defaults** resets the mappings.

**Saved passwords** or `about:logins` opens the local login manager. It supports editing, exact-origin HTTPS form fill, and encrypted backup import and export. The vault uses Windows DPAPI for the current Windows user, with optional Primary Password encryption. Backups use AES-GCM and a separately chosen password. The vault saves entries you add through the manager.

## Privacy controls

Privacy & Security includes HTTPS-only browsing, a WebView2 third-party cookie restriction, and clearing browser history, website data or cache. Restart all SilentFox windows after changing the third-party cookie setting. Saved passwords are excluded from clearing. **DNS over HTTPS (native requests)** applies to SilentFox's Rust clients, including the reader and catalog. WebView2 uses its own DNS configuration, and a configured browser proxy takes precedence for proxied requests.

The address-bar Translate button opens a language menu for Google Translate. Selecting a language sends the public HTTPS page address without its query or fragment and opens the translated page in a new tab.

**Settings → General → Allow RivaTuner compatibility** defaults to **Disabled**. Change it and restart SilentFox to allow RivaTuner to apply its own profile for the browser. If an older RTSS version still hooks the browser while disabled, set **Application detection level** to **None** for `SilentFox.exe`.

## Add-ons

Open **My extensions** with the puzzle button, **Ctrl+Shift+A** or `about:addons`. Search or browse Mozilla’s catalog and click **Add to SilentFox**. SilentFox prefers a publisher’s verified Chromium ZIP for the current version. For GitHub project homepages, it matches Mozilla’s XPI checksum to the Firefox artifact in the same stable release, then selects its corresponding Chromium, Chrome, or Edge ZIP. The full uBlock Origin 1.77.0 Chromium build also has a pinned publisher checksum. If no suitable verified native archive is available, SilentFox checks the Mozilla package against WebView2’s supported manifest features. The permission dialog identifies the selected build. When neither works, SilentFox reports the incompatibility.

Installs, switches and removals apply to the SilentFox profile. The manager also lists existing reader packages. It does not read the old Firefox Edition profile or launch Gecko.

`Convert-SilentFoxAddon.ps1 -Source addon.xpi -Output addon-silentfox.xpi` packages supported Firefox add-ons for SilentFox. For an add-on that needs Firefox-only APIs, pass a matching publisher release with `-ChromiumBuild browser-build.zip`. In particular, uBlock Origin 1.77.0 uses the verified Chromium archive from the same release. The converter runs offline and does not start a browser engine. It rejects unsupported Firefox-only manifests without a companion build. The browser restores registrations for enabled managed extensions when their installation folder moves.

## Lightweight reader

The square window button and a double-click on the empty tab strip maximize or restore the window within the monitor’s work area. **F11** enters full screen. **Esc** restores the previous window placement. Middle-clicking a tab closes it. Closing the last tab closes its window.

New tabs show local shortcuts. Use a tile’s menu to pin, edit or dismiss it, or drag to rearrange. The address bar completes local bookmarks, recent session addresses and shortcuts. Press **Enter** to visit the completion or search with the selected search engine.

**Menu → Settings** opens the native General, Home, Search, and Privacy & Security panels. Changes persist beside the executable in `silentfox-settings.json`. **Menu → Bookmarks → Import Firefox bookmarks** can read a detected Firefox profile or a selected HTML export. SilentFox keeps HTTP and HTTPS bookmarks, including their titles and folder paths. Use **Show all bookmarks** to search the library. Private windows use WebView2 InPrivate and SilentFox’s native network filters.

The black tab strip doubles as the draggable window title bar. Use the star or **Ctrl+D** to save or remove the current page. Saved links appear on the bookmarks bar and persist in `silentfox-bookmarks.json` beside the executable. The **Bookmarks** menu includes links that do not fit on the bar.

A standalone Windows browser prototype with an original Rust document renderer. Run **SilentFox.exe**, enter an HTTPS address and press **Go**. Select a blue link to follow it. **Back** returns to the preceding address. A sample page is [CERN’s World Wide Web project](https://info.cern.ch/hypertext/WWW/TheProject.html).

SilentFox decodes the HTTP character set and renders HTML and text through its Rust layout code and Windows GDI. Inline styles and embedded stylesheets support text color, background color, alignment, bold text and hidden elements. It lays out styled text as blocks. The menu command **Load address with site assets** can fetch up to four same-origin stylesheets or classic scripts for that navigation. Ordinary Go can also fetch up to four same-origin stylesheets and four bounded JPEG, PNG or WebP images, subject to page policies and filtering. Web fonts, flexbox and grid are outside this implementation.

Inline classic JavaScript runs after parsing in a fresh, fuel-limited QuickJS-NG WebAssembly instance with a 32 MiB memory ceiling. Scripts can read and update text through getElementById and ID-based querySelector. The guest receives no files, sockets, environment variables or cookies. Pages declaring Content Security Policy use static rendering with permitted styles and images. Simple same-origin GET search forms have a native input. Modules, events, complex forms and general web apps still require additional browser APIs.

Use the native YouTube search field to find public videos, or open a public YouTube watch URL and click **Play YouTube video** to play inside the window. **Stop** ends the player. Playback uses separate on-demand yt-dlp and mpv processes, with a target of up to 720p. They contact YouTube and its media CDN. Support depends on the public streams offered for that video. Accounts, live chat and the YouTube web interface are outside the native player. To deploy the helpers alongside another build, run install-media.ps1 with -AppDirectory and, if needed, -Tar pointing to bsdtar with LZMA support.

An optional `silentfox-filters` folder beside the executable activates a local filter pack on startup. It contains the uBlock Origin Firefox XPI as `ublock-origin.xpi` plus `privacy.txt`, `badware.txt`, `unbreak.txt` and `cookies.txt` from the official uAssets CDN. SilentFox reads these as local snapshots and uses supported unconditional rules. Moving the folder away disables startup filtering.

Ordinary navigation uses HTTPS, in-memory history and no telemetry or cookie jar. Cross-origin document redirects require a click. The document renderer shares the application process and has not undergone a security audit.

Build with cargo build --release --locked. The sandbox uses [QuickJS-NG v0.18.0](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0), vendored under its upstream license. The SHA-256 of qjs-wasi.wasm is 2c218412cb8b17e46ee91bea7556ec38f5b9b6bd6312fddd3ceeed14aa71eaaa.
