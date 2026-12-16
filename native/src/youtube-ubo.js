(() => {
    // Chromium needs this before YouTube's initial player scripts can wrap fetch.
    // See https://github.com/uBlockOrigin/uAssets/issues/30157#issuecomment-3328105361
    const host = location.hostname;
    if (
        location.protocol !== "https:" ||
        (host !== "youtube.com" &&
            !host.endsWith(".youtube.com") &&
            host !== "youtube-nocookie.com" &&
            !host.endsWith(".youtube-nocookie.com"))
    ) {
        return;
    }
    let policy;
    const replaceText = script => {
        const tt = globalThis.trustedTypes;
        if (tt?.getPropertyType?.("script", "textContent") === "TrustedScript") {
            policy ??= tt.createPolicy("userscript", { createScript: text => text });
            script.textContent = policy.createScript("");
        } else {
            script.textContent = "";
        }
    };
    const observer = new MutationObserver(records => {
        for (const record of records) {
            for (const node of record.addedNodes) {
                if (node.nodeName === "SCRIPT" && !node.src && node.textContent.includes('window,"fetch"')) {
                    // If this document disallows the policy, leave the script alone.
                    try { replaceText(node); } catch {}
                }
            }
        }
    });
    observer.observe(document, { childList: true, subtree: true });
    document.addEventListener("DOMContentLoaded", () => observer.disconnect(), { once: true });
})();
