(() => {
  if (window.top !== window || location.origin !== "https://addons.mozilla.org" ||
      window.__coveListingButton) return;
  window.__coveListingButton = true;
  const activeBlocker = __COVE_FULL_UBO__;
  const originals = new WeakMap();
  function update() {
    const listing = location.pathname.match(/^\/(?:[a-z0-9-]+\/)?firefox\/addon\/([a-z0-9_-]+)\/?$/i);
    const button = document.querySelector("a.GetFirefoxButton-button");
    if (!button) return;
    if (!listing) {
      const original = originals.get(button);
      if (original) {
        button.href = original.href;
        button.textContent = original.text;
        button.removeAttribute("data-cove-action");
        button.removeAttribute("title");
        originals.delete(button);
      }
      return;
    }
    if (!originals.has(button)) originals.set(button, { href: button.href, text: button.textContent });
    const target = new URL(location.pathname, location.origin);
    target.searchParams.set("cove-action", "install");
    const manage = listing[1] === "ublock-origin" && activeBlocker;
    const label = manage ? "Manage uBlock Origin" : "Add to Cove";
    const title = manage ? "Open settings for the active uBlock Origin extension" :
      "Check this package for Cove’s native reader or install it with Cove Firefox Edition";
    if (button.href !== target.href) button.href = target.href;
    if (button.textContent !== label) button.textContent = label;
    if (button.title !== title) button.title = title;
    button.dataset.coveAction = "install";
  }
  document.addEventListener("click", event => {
    if (event.target.closest?.("a[data-cove-action]")) event.stopImmediatePropagation();
  }, true);
  update();
  new MutationObserver(update).observe(document.documentElement, {
    subtree: true, childList: true, attributes: true, attributeFilter: ["href"]
  });
})();
