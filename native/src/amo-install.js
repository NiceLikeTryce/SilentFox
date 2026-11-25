(() => {
  if (window.top !== window || location.origin !== "https://addons.mozilla.org" ||
      window.__silentfoxListingButton) return;
  window.__silentfoxListingButton = true;
  const originals = new WeakMap();
  let checking = "";
  function update() {
    const listing = location.pathname.match(/^\/(?:[a-z0-9-]+\/)?firefox\/addon\/([a-z0-9_-]+)\/?$/i);
    if (checking !== location.pathname) checking = "";
    const button = document.querySelector("a.GetFirefoxButton-button");
    if (!button) return;
    if (!listing) {
      const original = originals.get(button);
      if (original) {
        button.href = original.href;
        button.textContent = original.text;
        button.removeAttribute("data-silentfox-action");
        button.removeAttribute("aria-busy");
        button.removeAttribute("title");
        originals.delete(button);
      }
      return;
    }
    if (!originals.has(button)) originals.set(button, { href: button.href, text: button.textContent });
    const target = new URL(location.pathname, location.origin);
    target.searchParams.set("silentfox-action", "install");
    const label = checking ? "Checking add-on…" : "Add to SilentFox";
    const title = "Review permissions and add this extension to SilentFox web tabs";
    if (button.href !== target.href) button.href = target.href;
    if (button.textContent !== label) button.textContent = label;
    if (button.title !== title) button.title = title;
    button.dataset.silentfoxAction = "install";
    button.setAttribute("aria-busy", String(Boolean(checking)));
  }
  window.addEventListener("silentfox-install-progress", event => {
    if (event.detail?.path !== location.pathname) return;
    checking = event.detail.busy ? location.pathname : "";
    update();
  });
  document.addEventListener("click", event => {
    if (event.target.closest?.("a[data-silentfox-action]")) {
      if (checking) event.preventDefault();
      event.stopImmediatePropagation();
    }
  }, true);
  update();
  new MutationObserver(update).observe(document.documentElement, {
    subtree: true, childList: true, attributes: true, attributeFilter: ["href"]
  });
})();
