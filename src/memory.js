// Keep the HTTP memory cache small while retaining Firefox's disk cache.
pref("browser.cache.memory.capacity", 16384);
// Retain fewer complete pages for instant back/forward navigation.
pref("browser.sessionhistory.max_total_viewers", 2);
// Load pinned background tabs when selected after session restore.
pref("browser.sessionstore.restore_pinned_tabs_on_demand", true);
// Skip speculative process and New Tab loading until they are needed.
pref("dom.ipc.processPrelaunch.enabled", false);
pref("browser.newtab.preload", false);
// Stop decoding hidden video sooner; audio and visible video stay active.
pref("media.suspend-background-video.delay-ms", 3000);
