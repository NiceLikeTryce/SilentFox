# Cove Browser

A small Windows browser launcher built in Rust. Cove configures a dedicated profile and restores the running window on a second launch. The bundled Firefox runtime owns the browser window and provides Gecko, menus, tabs, updates, and Firefox WebExtensions.

## Browse

Launch **Cove Browser.exe**. On first launch, review Firefox’s terms. Use **Ctrl+L** for the address bar, **Ctrl+T** for a new tab and **Ctrl+Shift+A** for extensions. Open **☰ → Settings** for Firefox’s built-in settings. To open a link or file with Cove, pass its address or path to the executable. The launcher also accepts `--settings`, `--new-tab`, `--new-window`, and `--private-window`.

The local start page uses DuckDuckGo. Cove defaults to strict tracking protection and HTTPS-only mode. Search suggestions start off and can be enabled in Settings. Policy turns off telemetry uploads, daily usage reports, and studies. Firefox security services, updates, visited websites, and installed extensions can make network requests. Settings you change in your profile take precedence over Cove’s defaults.

Cove limits the in-memory HTTP cache to 16 MiB and keeps two pages ready for instant back and forward navigation. Older pages may reload. Restored pinned tabs load when selected.

Tab processes and the New Tab page load on demand. Cove suspends decoding of eligible hidden videos after three seconds while audio keeps playing.

## Storage and updates

Keep the executable, `cove.ico`, and the complete `runtime` directory together in a writable folder. The `profile` directory contains your bookmarks, logins, history, and extensions. Firefox’s **Help → About Firefox** checks the bundled runtime for updates. Restart Cove after an engine update. The Rust host has no background updater.

## Build on Windows x64

1. Install the stable Rust MSVC toolchain and Visual Studio C++ Build Tools.
2. Run `cargo build --locked --release`. Copy `target/release/cove-browser.exe` beside `cove.ico` as `Cove Browser.exe`.
3. Use a clean Mozilla Windows x64 Firefox distribution for `runtime`. For a fresh setup, download Mozilla’s full installer, verify its Mozilla Corporation Authenticode signature, and extract its `core` directory as `runtime`.

The first run creates the profile and start page. Add-ons for a new profile can be installed through [Mozilla Add-ons](https://addons.mozilla.org/firefox/). The local installation includes signed uBlock Origin.
