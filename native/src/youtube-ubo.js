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

    // Passive fallback safety net: stays completely idle when uBO blocks ads,
    // and instantly skips/mutes if a pre-roll ad ever slips through on a fast new tab.
    let wasMuted = null;
    const skipIfAdShowing = (player) => {
        const isAd =
            player.classList.contains("ad-showing") ||
            player.classList.contains("ad-interrupting");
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
    };
    const attachPlayerGuard = () => {
        const player = document.getElementById("movie_player");
        if (!player || player.__sfUboGuard) return;
        player.__sfUboGuard = true;
        skipIfAdShowing(player);
        new MutationObserver(() => skipIfAdShowing(player)).observe(player, {
            attributes: true,
            attributeFilter: ["class"],
            childList: true,
            subtree: false,
        });
    };
    const watchForPlayer = () => {
        attachPlayerGuard();
        if (document.getElementById("movie_player")) return;
        const rootObs = new MutationObserver(() => {
            if (document.getElementById("movie_player")) {
                attachPlayerGuard();
                rootObs.disconnect();
            }
        });
        rootObs.observe(document.documentElement || document, {
            childList: true,
            subtree: true,
        });
    };
    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", watchForPlayer, { once: true });
    } else {
        watchForPlayer();
    }
    window.addEventListener("yt-navigate-finish", attachPlayerGuard);
})();
