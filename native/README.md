# Cove Native

A standalone Windows browser prototype with an original Rust document renderer. Run **Cove Native.exe**, enter an HTTPS address and press **Go**. Select a blue link to follow it. **Back** returns to the preceding address. A sample page is [CERN’s World Wide Web project](https://info.cern.ch/hypertext/WWW/TheProject.html).

The renderer parses HTML with html5ever through scraper, builds a list of text blocks, lays them out to the viewport, performs link hit testing and paints visible blocks through Windows GDI. The executable uses native controls and Rustls for HTTPS. It handles UTF-8 HTML and plain text. CSS, JavaScript, forms, media and interactive web apps are beyond this version.

Cove requests the selected document. Same-origin HTTPS redirects are followed. Cross-origin redirects require a click. Browsing history and loaded extension rules live in memory. Cove has no telemetry, cookie jar, page cache on disk or subresource loader. Sites and network intermediaries can still observe visits. Parsing and rendering currently share the UI process; this prototype has not received a security audit.

**Load XPI** reads a local package for the current session. Supported features include HTTPS GET search providers with a keyword, and static declarativeNetRequest domain block rules for top-level navigation. Search suggestions and extension icons are never fetched. JavaScript extensions, including uBlock Origin, require APIs this version does not implement. The importer reads declarations without executing package code or verifying publisher signatures.

Build with `cargo build --release --locked` in this directory. Run offline tests with `cargo test --locked`. The opt-in integration checks use a live CERN page and Mozilla’s Discogs search provider.
