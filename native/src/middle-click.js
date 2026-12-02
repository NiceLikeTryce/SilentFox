(() => {
    const token = "__NONCE__";
    let send = null;
    const resolveSend = () => {
        if (send) return send;
        const wv = window.chrome && window.chrome.webview;
        if (wv && typeof wv.postMessage === "function") {
            send = wv.postMessage.bind(wv);
        }
        return send;
    };
    resolveSend();
    let sent = "";
    let lastClear = 0;
    const notify = (state) => {
        const post = resolveSend();
        if (!post) return;
        if (state === "clear") {
            const now = performance.now();
            if (sent === "clear" && now - lastClear < 50) return;
            lastClear = now;
        }
        sent = state;
        try { post(token + ":" + state); } catch {}
    };
    for (const type of ["pointerdown", "mousedown"]) {
        addEventListener(type, (e) => {
            if (!e.isTrusted) return;
            if (e.button === 1) notify("down");
            else notify("clear");
        }, { capture: true, passive: true });
    }
    for (const type of ["pointerup", "mouseup", "auxclick"]) {
        addEventListener(type, (e) => {
            if (!e.isTrusted) return;
            if (e.button === 1) notify("up");
            else notify("clear");
        }, { capture: true, passive: true });
    }
    addEventListener("click", (e) => {
        if (e.isTrusted && e.button !== 1) notify("clear");
    }, { capture: true, passive: true });
    addEventListener("contextmenu", (e) => {
        if (e.isTrusted) notify("clear");
    }, { capture: true, passive: true });
    addEventListener("keydown", (e) => {
        if (e.isTrusted && !e.repeat && !["Shift", "Control", "Alt", "Meta"].includes(e.key)) {
            notify("clear");
        }
    }, { capture: true, passive: true });
})();
