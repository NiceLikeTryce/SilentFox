(() => {
    if (location.protocol !== "https:" && location.protocol !== "http:") return;
    const install = () => {
        const stylesheet = document.createElement("style");
        stylesheet.textContent = `
            @media (forced-colors: none) {
                ::-webkit-scrollbar { width: 14px !important; height: 14px !important; }
                ::-webkit-scrollbar-track, ::-webkit-scrollbar-corner { background: transparent !important; }
                ::-webkit-scrollbar-button { display: none !important; }
                ::-webkit-scrollbar-thumb {
                    background: rgba(117, 117, 117, calc(0.55 * var(--silentfox-scrollbar-strength, 0))) !important;
                    border: 4px solid transparent !important;
                    border-radius: 14px !important;
                    background-clip: padding-box !important;
                }
                ::-webkit-scrollbar-thumb:hover, ::-webkit-scrollbar-thumb:active {
                    background-color: rgba(117, 117, 117, 0.72) !important;
                    border-width: 3px !important;
                }
            }
        `;
        document.documentElement.append(stylesheet);

        const effects = new WeakMap();
        const reduceMotion = matchMedia("(prefers-reduced-motion: reduce)");
        const property = "--silentfox-scrollbar-strength";
        document.addEventListener("scroll", event => {
            const element = event.target === document ? document.documentElement : event.target;
            if (!(element instanceof HTMLElement)) return;
            const visible = effects.get(element);
            if (visible) {
                visible.lastScroll = performance.now();
                if (visible.frame) {
                    cancelAnimationFrame(visible.frame);
                    visible.frame = 0;
                    element.style.setProperty(property, "1");
                    visible.hold();
                }
                return;
            }
            const effect = {lastScroll: performance.now(), frame: 0, hold: null};
            effects.set(element, effect);
            element.style.setProperty(property, "1");
            const end = () => {
                element.style.removeProperty(property);
                effects.delete(element);
            };
            const startFade = () => {
                const remaining = 650 - (performance.now() - effect.lastScroll);
                if (remaining > 0) {
                    setTimeout(startFade, remaining);
                    return;
                }
                if (reduceMotion.matches || !element.isConnected) {
                    end();
                    return;
                }
                const start = performance.now();
                const fade = time => {
                    const progress = Math.max(0, (time - start) / 220);
                    if (progress >= 1 || !element.isConnected) {
                        end();
                        return;
                    }
                    const eased = progress * progress * (3 - 2 * progress);
                    element.style.setProperty(property, (1 - eased).toFixed(2));
                    effect.frame = requestAnimationFrame(fade);
                };
                effect.frame = requestAnimationFrame(fade);
            };
            effect.hold = () => setTimeout(startFade, 650);
            effect.hold();
        }, {capture: true, passive: true});
    };
    if (document.documentElement) install();
    else document.addEventListener("DOMContentLoaded", install, {once: true});
})();
