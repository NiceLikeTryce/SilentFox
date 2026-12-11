(() => {
    if (!/(^|\.)youtube\.com$/.test(location.hostname)) return;
    if (window.__silentfoxYtAdblock) return;
    window.__silentfoxYtAdblock = true;

    const AD_KEYS = [
        "adPlacements",
        "playerAds",
        "adSlots",
        "adBreakHeartbeatParams",
        "adSafetyReason",
    ];

    function pruneAds(obj) {
        if (!obj || typeof obj !== "object") return obj;
        for (const k of AD_KEYS) {
            if (k in obj) {
                try {
                    if (Array.isArray(obj[k])) obj[k] = [];
                    else delete obj[k];
                } catch {}
            }
        }
        if (obj.playerResponse && typeof obj.playerResponse === "object") {
            pruneAds(obj.playerResponse);
        }
        if (obj.auxiliaryUi?.messageRenderers?.bkaEnforcementMessageViewModel) {
            try { delete obj.auxiliaryUi.messageRenderers.bkaEnforcementMessageViewModel; } catch {}
        }
        return obj;
    }

    // Intercept initial ytInitialPlayerResponse before YouTube's player reads it.
    let initialPlayer;
    try {
        Object.defineProperty(window, "ytInitialPlayerResponse", {
            configurable: true,
            get() { return initialPlayer; },
            set(v) { initialPlayer = pruneAds(v); },
        });
    } catch {}

    // Prune /youtubei/v1/player and /youtubei/v1/next JSON responses cleanly.
    const origParse = JSON.parse;
    JSON.parse = function(text, reviver) {
        const res = origParse.call(this, text, reviver);
        if (res && typeof res === "object" && (
            "adPlacements" in res || "playerAds" in res || "adSlots" in res ||
            (res.playerResponse && typeof res.playerResponse === "object")
        )) {
            pruneAds(res);
        }
        return res;
    };

    const origJson = Response.prototype.json;
    Response.prototype.json = function() {
        return origJson.call(this).then(data => pruneAds(data));
    };

    // Hide feed, banner, sidebar, and overlay ads purely via CSS (zero CPU polling).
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

    // Fallback: if an ad slips into the player, fast-forward and click Skip immediately.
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
