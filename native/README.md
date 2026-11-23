# Cove Native

The square window button or **F11** toggles fullscreen on the current monitor. Press **Esc** to return to the previous window placement.

The black tab strip doubles as the draggable window title bar. Use the star or **Ctrl+D** to save or remove the current page. Saved links appear on the bookmarks bar and persist in `cove-bookmarks.json` beside the executable. The **Bookmarks** menu includes links that do not fit on the bar.

A standalone Windows browser prototype with an original Rust document renderer. Run **Cove Native.exe**, enter an HTTPS address and press **Go**. Select a blue link to follow it. **Back** returns to the preceding address. A sample page is [CERN’s World Wide Web project](https://info.cern.ch/hypertext/WWW/TheProject.html).

Cove renders UTF-8 HTML and text through its Rust layout code and Windows GDI. Inline styles and embedded stylesheets support text color, background color, alignment, bold text and hidden elements. It lays out styled text as blocks. The menu command **Load address with site assets** can fetch up to four same-origin stylesheets or classic scripts for that navigation. Ordinary Go fetches only the document. Web fonts, flexbox and grid are outside this implementation.

Inline classic JavaScript runs after parsing in a fresh, fuel-limited QuickJS-NG WebAssembly instance with a 32 MiB memory ceiling. Scripts can read and update text through getElementById and ID-based querySelector. The guest receives no files, sockets, environment variables or cookies. Pages declaring Content Security Policy fall back to static content. Modules, events, forms and general web apps still require additional browser APIs.

Open a public YouTube watch URL and click **Play YouTube video** to play inside the window. **Stop** ends the player. Playback uses separate on-demand yt-dlp and mpv processes, with a target of up to 720p. They contact YouTube and its media CDN. Support depends on the public streams offered for that video. Accounts, live chat and the YouTube web interface are outside the native player. To deploy the helpers alongside another build, run install-media.ps1 with -AppDirectory and, if needed, -Tar pointing to bsdtar with LZMA support.

The puzzle button, Ctrl+Shift+A, or about:addons opens the native extension manager. Install from file checks a local Firefox XPI and saves supported packages in cove-extensions beside the executable. The package menu can disable, enable or remove an extension. Supported features include search providers, declarative domain rules and scoped CSS/JavaScript content scripts using the limited Cove DOM and WebAssembly sandbox. Selecting a uBlock Origin Firefox XPI imports the packaged EasyList, EasyPrivacy and Peter Lowe lists. Cove runs its own network and cosmetic filtering using adblock-rust. Full uBlock Origin, background pages, scriptlets, dashboard controls, automatic list updates and interception of media helpers’ internal requests remain unsupported. Loading a package does not verify its publisher signature.

An optional `cove-filters` folder beside the executable activates a local filter pack on startup. It contains the uBlock Origin Firefox XPI as `ublock-origin.xpi` plus `privacy.txt`, `badware.txt`, `unbreak.txt` and `cookies.txt` from the official uAssets CDN. Cove reads these as local snapshots and uses supported unconditional rules. Moving the folder away disables startup filtering.

Ordinary navigation uses HTTPS, in-memory history and no telemetry or cookie jar. Cross-origin document redirects require a click. The document renderer shares the application process and has not undergone a security audit.

Build with cargo build --release --locked. The sandbox uses [QuickJS-NG v0.18.0](https://github.com/quickjs-ng/quickjs/releases/tag/v0.18.0), vendored under its upstream license. The SHA-256 of qjs-wasi.wasm is 2c218412cb8b17e46ee91bea7556ec38f5b9b6bd6312fddd3ceeed14aa71eaaa.
