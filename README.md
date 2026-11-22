# Cove Browser

A small Windows browser launcher built in Rust. Cove configures a dedicated profile and restores the running window on a second launch. The bundled Firefox runtime owns the browser window and provides Gecko, menus, tabs, updates, and Firefox WebExtensions.

## Browse

Launch **Cove Browser.exe**. On first launch, review Firefox’s terms and choose whether to continue. Use **Ctrl+L** for the address bar, **Ctrl+T** for a new tab and **Ctrl+Shift+A** for extensions. Open **☰ → Settings** for Firefox’s built-in settings, in their original sections and order. You can also enter `about:preferences` in the address bar.

The local start page uses DuckDuckGo. Cove defaults to strict tracking protection and HTTPS-only mode. Telemetry uploads, daily usage reports, studies, and search suggestions are turned off by policy. Firefox security services, updates, visited websites, and installed extensions can make network requests. Cove writes the defaults from `src/privacy.js` to its bundled runtime. Settings you change in the browser’s profile take precedence over those defaults.

## Storage and updates

Keep the executable, `cove.ico`, and the complete `runtime` directory together in a writable folder. The `profile` directory contains your bookmarks, logins, history, and extensions. Firefox’s **Help → About Firefox** checks the bundled runtime for updates. Restart Cove after an engine update. The Rust host has no background updater.

## Build on Windows x64

1. Install the stable Rust MSVC toolchain and Visual Studio C++ Build Tools.
2. Run `cargo build --locked --release`. Copy `target/release/cove-browser.exe` beside `cove.ico` as `Cove Browser.exe`.
3. Use a clean Mozilla Windows x64 Firefox distribution for `runtime`. For a fresh setup, download Mozilla’s full installer, verify its Mozilla Corporation Authenticode signature, and extract its `core` directory as `runtime`.

The first run creates the profile and start page. Add-ons for a new profile can be installed through [Mozilla Add-ons](https://addons.mozilla.org/firefox/). The local installation includes signed uBlock Origin.
