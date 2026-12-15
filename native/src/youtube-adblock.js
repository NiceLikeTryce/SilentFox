(() => {
    if (!/(^|\.)youtube\.com$/.test(location.hostname)) return;
    if (window.__silentfoxYtAdblock) return;
    window.__silentfoxYtAdblock = true;

    // Fallback-only lightweight YouTube ad hiding when uBlock Origin is disabled.
    const CSS = [
        "ytd-ad-slot-renderer",
        "ytd-in-feed-ad-layout-renderer",
        "ytd-banner-promo-renderer",
        "ytd-promoted-sparkles-web-renderer",
        "ytd-promoted-sparkles-text-search-renderer",
        "ytd-display-ad-renderer",
        "ytd-companion-slot-renderer",
        "ytd-player-legacy-desktop-watch-ads-renderer",
        "#player-ads",
        ".ytp-ad-overlay-container",
        ".ytp-ad-text-overlay",
        ".ytp-featured-product",
    ].join(",") + "{display:none!important;}";

    function injectCss() {
        if (document.getElementById("sf-yt-adblock-css")) return;
        const style = document.createElement("style");
        style.id = "sf-yt-adblock-css";
        style.textContent = CSS;
        (document.head || document.documentElement)?.appendChild(style);
    }

    let wasMuted = null;
    function skipActiveAd(player) {
        const isAd = player.classList.contains("ad-showing") || player.classList.contains("ad-interrupting");
        const video = player.querySelector("video.html5-main-video");
        if (!isAd) {
            if (wasMuted !== null && video) {
                video.muted = wasMuted;
                wasMuted = null;
            }
            return;
        }
        if (video) {
            if (wasMuted === null) wasMuted = video.muted;
            video.muted = true;
            if (Number.isFinite(video.duration) && video.duration > 0) {
                try { video.currentTime = video.duration; } catch {}
            }
        }
        const skip = player.querySelector(
            ".ytp-skip-ad-button, .ytp-ad-skip-button, .ytp-ad-skip-button-modern"
        );
        if (skip) {
            try { skip.click(); } catch {}
        }
    }

    function watchPlayer() {
        injectCss();
        const player = document.getElementById("movie_player");
        if (!player || player.__sfWatched) return;
        player.__sfWatched = true;
        skipActiveAd(player);
        new MutationObserver(() => skipActiveAd(player)).observe(player, {
            attributes: true,
            attributeFilter: ["class"],
            childList: true,
            subtree: false,
        });
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", watchPlayer, { once: true });
    } else {
        watchPlayer();
    }
    window.addEventListener("yt-navigate-finish", watchPlayer);
})();
