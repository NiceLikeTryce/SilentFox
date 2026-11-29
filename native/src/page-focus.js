(() => {
    // A repeat activation replaces the previous attempt for this document.
    const attempt = Symbol.for("silentfox.page-focus.attempt");
    window[attempt]?.();
    if (!/^https?:$/.test(location.protocol) || document.hidden) return;

    const host = location.hostname;
    const youtube = host === "youtube.com" || host.endsWith(".youtube.com") ||
        host === "youtube-nocookie.com" || host.endsWith(".youtube-nocookie.com");
    const youtubeVideo = youtube && /^\/(watch|shorts|live|embed)(\/|$)/.test(location.pathname);
    const videoSite = /(^|\.)(twitch\.tv|vimeo\.com|netflix\.com)$/.test(host);
    const selectors = [
        "[role='search'] input",
        "input[role='searchbox'], input[type='search']",
        "input[aria-label*='search' i], input[placeholder*='search' i]",
        "input[name='q'], input[name='query'], input[name='search'], input[name='s']"
    ];
    const visible = (element, minWidth = 1, minHeight = 1) => {
        const rect = element.getBoundingClientRect();
        const style = getComputedStyle(element);
        return rect.width >= minWidth && rect.height >= minHeight &&
            style.visibility === "visible" && style.opacity !== "0" &&
            rect.bottom > 0 && rect.right > 0 && rect.top < innerHeight && rect.left < innerWidth &&
            !element.closest("[inert], [aria-hidden='true']");
    };
    const searchBox = () => {
        for (const selector of selectors) {
            for (const input of document.querySelectorAll(selector)) {
                if (!input.disabled && !input.readOnly && /^(text|search|url)$/.test(input.type) &&
                    visible(input) && !input.closest("[role='dialog'], dialog")) return input;
            }
        }
        return null;
    };
    const videoPlayer = () => {
        if (youtube) {
            if (!youtubeVideo) return null;
            return [...document.querySelectorAll(
                "#movie_player, ytd-reel-video-renderer[is-active] .html5-video-player, .html5-video-player"
            )].find(player => visible(player, 180, 120)) || null;
        }
        const videos = [...document.querySelectorAll("video")].filter(video =>
            (videoSite || video.controls || !video.paused) && visible(video, 225, 120));
        videos.sort((a, b) => b.clientWidth * b.clientHeight - a.clientWidth * a.clientHeight);
        const video = videos[0];
        return video?.closest("[data-a-target='video-player'], .vp-video-wrapper") || video || null;
    };
    const focusPlayer = player => {
        const tabIndex = player.getAttribute("tabindex");
        const outline = player.style.getPropertyValue("outline");
        const priority = player.style.getPropertyPriority("outline");
        if (document.activeElement === player && outline === "none" && priority === "important") return true;
        const restore = () => {
            if (tabIndex === null && player.getAttribute("tabindex") === "-1") {
                player.removeAttribute("tabindex");
            }
            if (player.style.getPropertyValue("outline") === "none" &&
                player.style.getPropertyPriority("outline") === "important") {
                if (outline) player.style.setProperty("outline", outline, priority);
                else player.style.removeProperty("outline");
            }
        };
        if (tabIndex === null && player.tabIndex < 0) player.setAttribute("tabindex", "-1");
        player.style.setProperty("outline", "none", "important");
        player.focus({ preventScroll: true });
        if (document.activeElement !== player) {
            restore();
            return false;
        }
        player.addEventListener("blur", restore, { once: true });
        return true;
    };

    const controller = new AbortController();
    const stop = () => {
        controller.abort();
        clearTimeout(timer);
        if (window[attempt] === stop) delete window[attempt];
    };
    let timer = 0;
    const deadline = performance.now() + 2000;
    window[attempt] = stop;
    const options = { capture: true, signal: controller.signal };
    for (const event of ["pointerdown", "keydown", "wheel", "pagehide"]) {
        window.addEventListener(event, stop, options);
    }
    let wasFocused = false;
    const check = () => {
        const ready = document.hasFocus();
        if (document.hidden || (wasFocused && !ready)) return stop();
        wasFocused = ready;
        const expired = performance.now() >= deadline;
        if (ready) {
            const current = document.activeElement;
            const editing = current?.matches("input, textarea, select, [contenteditable]:not([contenteditable='false'])");
            const player = editing ? null : videoPlayer();
            if (player && focusPlayer(player)) return stop();
            if ((!youtubeVideo && !videoSite) || expired) {
                const search = searchBox();
                if (editing && current !== search) return stop();
                if (search) {
                    search.focus({ preventScroll: true });
                    return stop();
                }
            }
        }
        if (expired) stop();
        else timer = setTimeout(check, 80);
    };
    check();
})();
