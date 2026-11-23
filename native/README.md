# Cove Native

Normal HTTPS tabs embed the installed Microsoft Edge WebView2 runtime inside the Rust window. Pages run their own HTML, CSS, JavaScript, media and sign-in flows. Each open site tab has a live web view. Tabs share one environment and a private Cove-specific profile at `cove-web-profile` beside the executable. Site cookies and logins can persist there. Hidden tabs request a lower memory budget. Closing the last web tab releases the controllers and the environment.

The start page, bookmarks and extension catalog use the native UI. The browser menu also opens the current address in a lightweight reader tab. The reader uses the original Rust engine and the limitations described below.

When the full Chromium distribution of uBlock Origin is installed at `full-extensions/uBlock0.chromium`, Cove enables it through the WebView2 profile extension API before the first site navigation. The browser menu can open its dashboard. Full web tabs use the real extension for filtering. The imported Firefox XPI packages and community filter snapshots described below apply to the native reader. The WebView2 runtime determines which Chromium extension manifests are supported.

## Lightweight reader

The square window button or **F11** toggles fullscreen on the current monitor. Press **Esc** to return to the previous window placement.

The black tab strip doubles as the draggable window title bar. Use the star or **Ctrl+D** to save or remove the current page. Saved links appear on the bookmarks bar and persist in `cove-bookmarks.json` beside the executable. The **Bookmarks** menu includes links that do not fit on the bar.

A standalone Windows browser prototype with an original Rust document renderer. Run **Cove Native.exe**, enter an HTTPS address and press **Go**. Select a blue link to follow it. **Back** returns to the preceding address. A sample page is [CERN’s World Wide Web project](https://info.cern.ch/hypertext/WWW/TheProject.html).

Cove decodes the HTTP character set and renders HTML and text through its Rust layout code and Windows GDI. Inline styles and embedded stylesheets support text color, background color, alignment, bold text and hidden elements. It lays out styled text as blocks. The menu command **Load address with site assets** can fetch up to four same-origin stylesheets or classic scripts for that navigation. Ordinary Go can also fetch up to four same-origin stylesheets and four bounded JPEG, PNG or WebP images, subject to page policies and filtering. Web fonts, flexbox and grid are outside this implementation.

Inline classic JavaScript runs after parsing in a fresh, fuel-limited QuickJS-NG WebAssembly instance with a 32 MiB memory ceiling. Scripts can read and update text through getElementById and ID-based querySelector. The guest receives no files, sockets, environment variables or cookies. Pages declaring Content Security Policy use static rendering with permitted styles and images. Simple same-origin GET search forms have a native input. Modules, events, complex forms and general web apps still require additional browser APIs.

Use the native YouTube search field to find public videos, or open a public YouTube watch URL and click **Play YouTube video** to play inside the window. **Stop** ends the player. Playback uses separate on-demand yt-dlp and mpv processes, with a target of up to 720p. They contact YouTube and its media CDN. Support depends on the public streams offered for that video. Accounts, live chat and the YouTube web interface are outside the native player. To deploy the helpers alongside another build, run install-media.ps1 with -AppDirectory and, if needed, -Tar pointing to bsdtar with LZMA support.

The puzzle button, Ctrl+Shift+A, or about:addons opens the native extension manager. Search queries are sent to the Mozilla Add-ons catalog when submitted. Browse add-ons opens addons.mozilla.org in Cove. On a public extension listing, Add to Firefox opens a Cove installation prompt showing the publisher and requested permissions. Cove verifies the XPI against the SHA-256 digest and size from Mozilla before its native compatibility check. Install from file checks a local Firefox XPI and saves supported packages in cove-extensions beside the executable. The package menu can disable, enable or remove an extension. Supported features include search providers, declarative domain rules and scoped CSS/JavaScript content scripts using the limited Cove DOM and WebAssembly sandbox. Selecting a uBlock Origin Firefox XPI imports the packaged EasyList, EasyPrivacy and Peter Lowe lists. Cove runs its own network and cosmetic filtering using adblock-rust. Full uBlock Origin, background pages, scriptlets, dashboard controls, automatic list updates and interception of media helpers’ internal requests remain unsupported. Loading a package does not verify its publisher signature.

An optional `cove-filters` folder beside the executable activates a local filter pack on startup. It contains the uBlock Origin Firefox XPI as `ublock-origin.xpi` plus `privacy.txt`, `badware.txt`, `unbreak.txt` and `cookies.txt` from the official uAssets CDN. Cove reads these as local snapshots and uses supported unconditional rules. Moving the folder away disables startup filtering.

Ordinary navigation uses HTTPS, in-memory history and no telemetry or cookie jar. Cross-origin document redirects require a click. The document renderer shares the application process and has not undergone a security audit.

Build with cargo build --release --locked. The sandbox uses [QuickJS-NG v0.18.0](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0), vendored under its upstream license. The SHA-256 of qjs-wasi.wasm is 2c218412cb8b17e46ee91bea7556ec38f5b9b6bd6312fddd3ceeed14aa71eaaa.
