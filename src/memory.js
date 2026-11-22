// Keep the HTTP memory cache small while retaining Firefox's disk cache.
pref("browser.cache.memory.capacity", 16384);
// Retain fewer complete pages for instant back/forward navigation.
pref("browser.sessionhistory.max_total_viewers", 2);
// Load pinned background tabs when selected after session restore.
pref("browser.sessionstore.restore_pinned_tabs_on_demand", true);
