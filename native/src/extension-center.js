(function () {
  if (location.protocol !== 'chrome-extension:') return;
  if (window !== window.top) return;

  function centerIfNarrow() {
    if (window.__sf_is_action_popup) return;
    const html = document.documentElement;
    const body = document.body;
    if (!html || !body) return;
    const vw = window.innerWidth;
    if (vw < 720) return;

    const cs = getComputedStyle(body);
    const bodyRect = body.getBoundingClientRect();
    let contentW = Math.round(bodyRect.width);
    if (contentW >= vw - 40) {
      let maxChild = 0;
      for (const el of body.children) {
        if (el.tagName === 'SCRIPT' || el.tagName === 'STYLE') continue;
        const r = el.getBoundingClientRect();
        if (r.width > maxChild && r.height > 40) maxChild = Math.round(r.width);
      }
      if (maxChild > 0) contentW = maxChild;
    }

    // Center compact extension popups / narrow options UIs (like Dark Reader's 260px panel)
    // while leaving full-width dashboards (like uBlock Origin) completely untouched.
    if (contentW >= 140 && contentW <= Math.min(680, vw * 0.6)) {
      if (!document.getElementById('sf-ext-center-style')) {
        const bg = cs.backgroundColor && cs.backgroundColor !== 'rgba(0, 0, 0, 0)'
          ? cs.backgroundColor
          : '#161b22';
        const style = document.createElement('style');
        style.id = 'sf-ext-center-style';
        style.textContent = `
          html {
            min-height: 100vh !important;
            width: 100% !important;
            display: flex !important;
            align-items: center !important;
            justify-content: center !important;
            background: ${bg} !important;
            margin: 0 !important;
            padding: 24px !important;
            box-sizing: border-box !important;
          }
          body {
            margin: 0 auto !important;
            box-shadow: 0 12px 36px rgba(0, 0, 0, 0.42) !important;
            border-radius: 10px !important;
          }
        `;
        (document.head || html).appendChild(style);
      }
    }
  }

  window.addEventListener('DOMContentLoaded', () => {
    centerIfNarrow();
    setTimeout(centerIfNarrow, 100);
    setTimeout(centerIfNarrow, 320);
  });
  window.addEventListener('load', () => {
    centerIfNarrow();
    setTimeout(centerIfNarrow, 150);
  });
})();
