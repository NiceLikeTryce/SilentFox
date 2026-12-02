(() => {
    // Chromium needs this before YouTube's initial player scripts can wrap fetch.
    // See https://github.com/uBlockOrigin/uAssets/issues/30157#issuecomment-3328105361
    if (location.origin !== "https://www.youtube.com") return;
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
