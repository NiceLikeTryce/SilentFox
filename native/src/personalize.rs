use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use url::Url;
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub url: String,
}
pub const MAX_HOME_SHORTCUTS: usize = 7; // The eighth slot is Add shortcut.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub window_state: Option<crate::window_state::WindowState>,
    pub suggestions: bool,
    pub show_vpn_button: bool,
    pub inline_completion: bool,
    pub address_choices: Vec<(String, u32)>,
    pub address_titles: std::collections::BTreeMap<String, String>,
    pub shortcut_rows: usize,
    pub bookmarks_bar: bool,
    pub bookmarks_bar_mode: usize, // 0 = Always Show, 1 = Never Show, 2 = Only Show on New Tab
    pub show_home_button: bool,
    pub show_extensions_button: bool,
    pub auto_hide_downloads_button: bool,
    pub always_open_downloads_panel: bool,
    pub toolbar_folders: Vec<String>,
    pub search: usize,
    pub zoom: usize,
    pub appearance: usize,
    pub tracking: usize,
    pub autofill: bool,
    pub passwords: bool,
    pub restore_sessions: bool,
    pub rivatuner_compatibility: bool,
    pub keyboard: crate::shortcuts::Bindings,
    pub https_only: bool,
    pub isolate_sites: bool,
    pub secure_dns: usize,
    pub recent_tiles: bool,
    pub home_background: crate::home_page::Background,
    pub show_weather: bool,
    pub show_wallpaper: bool,
    pub show_theme_banners: bool,
    pub weather_location: Option<crate::home_page::Location>,
    pub weather_fahrenheit: bool,
    pub home_url: Option<String>,
    pub toolbar_theme: usize,
    pub imported_theme: Option<crate::theme::Imported>,
    pub theme_library: Vec<crate::theme::Imported>,
    pub pinch_zoom: bool,
    pub swipe_navigation: bool,
    pub blocked_permissions: [bool; 4],
    pub shortcuts: Vec<Shortcut>,
    pub shortcut_order: Vec<String>,
    pub dismissed_shortcuts: Vec<String>,
    // Firefox-style History & Site Data preferences
    pub history_mode: usize, // 0 = Remember history, 1 = Never remember history, 2 = Custom
    pub remember_browsing_history: bool,
    pub clear_on_close: bool,
    pub clear_on_close_history: bool,
    pub clear_on_close_cookies: bool,
    pub clear_on_close_cache: bool,
    pub clear_on_close_downloads: bool,
    pub history_retention: usize, // 0 = Forever, 1 = 30d, 2 = 90d, 3 = 180d, 4 = 1y
    // Sleeping Tabs, Updates, Downloads & Firefox-parity preferences
    pub sleep_tabs: bool,
    pub sleep_tabs_minutes: u32,
    pub auto_check_updates: bool,
    pub downloads_dir: Option<String>,
    pub ask_download_location: bool,
    pub smooth_scroll: bool,
    pub warn_close_multiple_tabs: bool,
    pub open_links_in_tabs: bool,
    pub send_dnt: bool,
    pub private_addons: Vec<String>,
    pub pinned_extensions: Vec<String>,
    pub extension_order: Vec<String>,
}
pub const MAX_PINNED_EXTENSIONS: usize = 3;
pub const ZOOMS: [u32; 9] = [67, 80, 90, 100, 110, 125, 150, 175, 200];
// Positions are stored in silentfox-settings.json. Append new providers to preserve saved choices.
const ENGINES: [(&str, &str, &str); 4] = [
    ("DuckDuckGo", "https://duckduckgo.com/", "q"),
    ("Google", "https://www.google.com/search", "q"),
    ("Bing", "https://www.bing.com/search", "q"),
    ("Yahoo", "https://search.yahoo.com/search", "p"),
];
impl Default for Prefs {
    fn default() -> Self {
        Self {
            window_state: None,
            suggestions: true,
            show_vpn_button: true,
            inline_completion: true,
            address_choices: Vec::new(),
            address_titles: Default::default(),
            shortcut_rows: 1,
            bookmarks_bar: true,
            bookmarks_bar_mode: 0,
            show_home_button: true,
            show_extensions_button: true,
            auto_hide_downloads_button: true,
            always_open_downloads_panel: true,
            toolbar_folders: Vec::new(),
            search: 0,
            zoom: 3,
            appearance: 0,
            tracking: 1,
            autofill: false,
            passwords: false,
            restore_sessions: true,
            rivatuner_compatibility: false,
            keyboard: Default::default(),
            https_only: false,
            isolate_sites: false,
            secure_dns: silentfox::secure_dns::DEFAULT_PROVIDER,
            recent_tiles: true,
            home_background: Default::default(),
            show_weather: true,
            show_wallpaper: true,
            show_theme_banners: false,
            weather_location: None,
            weather_fahrenheit: true,
            home_url: None,
            toolbar_theme: 0,
            imported_theme: None,
            theme_library: Vec::new(),
            pinch_zoom: true,
            swipe_navigation: true,
            blocked_permissions: [false; 4],
            dismissed_shortcuts: Vec::new(),
            shortcut_order: Vec::new(),
            history_mode: 0,
            remember_browsing_history: true,
            clear_on_close: false,
            clear_on_close_history: true,
            clear_on_close_cookies: false,
            clear_on_close_cache: true,
            clear_on_close_downloads: false,
            history_retention: 0,
            sleep_tabs: true,
            sleep_tabs_minutes: 15,
            auto_check_updates: true,
            downloads_dir: None,
            ask_download_location: false,
            smooth_scroll: true,
            warn_close_multiple_tabs: false,
            open_links_in_tabs: true,
            send_dnt: true,
            private_addons: vec!["web:ubo".into()],
            pinned_extensions: Vec::new(),
            extension_order: Vec::new(),
            shortcuts: [
                ("YouTube", "https://www.youtube.com/"),
                ("Mozilla", "https://www.mozilla.org/"),
                ("Wikipedia", "https://www.wikipedia.org/"),
                ("DuckDuckGo", "https://duckduckgo.com/"),
            ]
            .into_iter()
            .map(|(n, u)| Shortcut {
                name: n.into(),
                url: u.into(),
            })
            .collect(),
        }
    }
}
impl Prefs {
    pub fn bookmarks_bar_visible(&self, on_new_tab: bool) -> bool {
        match self.bookmarks_bar_mode {
            1 => false,
            2 => on_new_tab,
            _ => self.bookmarks_bar,
        }
    }
    pub fn set_bookmarks_bar_mode(&mut self, mode: usize) {
        self.bookmarks_bar_mode = mode.min(2);
        self.bookmarks_bar = self.bookmarks_bar_mode != 1;
    }
    pub fn is_extension_pinned(&self, key: &str) -> bool {
        self.pinned_extensions.iter().any(|k| k == key)
    }
    pub fn toggle_pin_extension(&mut self, key: &str) -> Result<bool, &'static str> {
        if let Some(pos) = self.pinned_extensions.iter().position(|k| k == key) {
            self.pinned_extensions.remove(pos);
            return Ok(false);
        }
        if self.pinned_extensions.len() >= MAX_PINNED_EXTENSIONS {
            return Err("You can pin up to 3 extensions to the toolbar.");
        }
        self.pinned_extensions.push(key.to_owned());
        Ok(true)
    }
    pub fn move_extension_up(&mut self, key: &str, visible_keys: &[String]) {
        for k in visible_keys {
            if !self.extension_order.iter().any(|x| x == k) {
                self.extension_order.push(k.clone());
            }
        }
        if let Some(vis_pos) = visible_keys.iter().position(|k| k == key) {
            if vis_pos == 0 {
                return;
            }
            let prev_key = &visible_keys[vis_pos - 1];
            let a = self.extension_order.iter().position(|k| k == key);
            let b = self.extension_order.iter().position(|k| k == prev_key);
            if let (Some(ai), Some(bi)) = (a, b) {
                self.extension_order.swap(ai, bi);
            }
        }
    }
    pub fn move_extension_down(&mut self, key: &str, visible_keys: &[String]) {
        for k in visible_keys {
            if !self.extension_order.iter().any(|x| x == k) {
                self.extension_order.push(k.clone());
            }
        }
        if let Some(vis_pos) = visible_keys.iter().position(|k| k == key) {
            if vis_pos + 1 >= visible_keys.len() {
                return;
            }
            let next_key = &visible_keys[vis_pos + 1];
            let a = self.extension_order.iter().position(|k| k == key);
            let b = self.extension_order.iter().position(|k| k == next_key);
            if let (Some(ai), Some(bi)) = (a, b) {
                self.extension_order.swap(ai, bi);
            }
        }
    }
    pub fn ordered_extension_indices(&self, rows: &[crate::packages::Entry]) -> Vec<usize> {
        let mut indices: Vec<usize> = (0..rows.len()).collect();
        indices.sort_by_key(|&i| {
            self.extension_order
                .iter()
                .position(|k| k == &rows[i].key)
                .unwrap_or(usize::MAX)
        });
        indices
    }
    pub fn load(dir: &Path) -> io::Result<Self> {
        match fs::read(dir.join("silentfox-settings.json")) {
            Ok(bytes) => {
                let mut p: Self = serde_json::from_slice(&bytes)?;
                p.shortcut_rows = p.shortcut_rows.min(1);
                if p.search == 4 {
                    // Index four was Yandex in profiles saved before this change.
                    p.search = Self::default().search;
                }
                if p.search >= ENGINES.len()
                    || p.zoom >= ZOOMS.len()
                    || p.appearance >= 3
                    || p.tracking >= 3
                    || p.secure_dns > 5
                    || p.history_mode > 2
                    || p.history_retention > 4
                    || p.theme_library.len() > 64
                    || (p.toolbar_theme >= 3 && p.active_theme().is_none())
                    || p.shortcuts.len() > 64
                    || p.home_url
                        .as_deref()
                        .is_some_and(|url| crate::url_drop::parse(url).is_none())
                    || p.shortcuts
                        .iter()
                        .any(|s| silentfox::web_destination(&s.url, None).is_err())
                {
                    return Err(io::Error::other("Invalid SilentFox settings."));
                }
                Ok(p)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e),
        }
    }
    pub fn update(dir: &Path, change: impl FnOnce(&mut Self)) -> io::Result<Self> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(dir.join("silentfox-settings.lock"))?;
        lock.lock()?;
        let mut p = Self::load(dir)?;
        change(&mut p);
        let temp = dir.join(format!("silentfox-settings-{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(&p)?)?;
        fs::rename(temp, dir.join("silentfox-settings.json"))?;
        Ok(p)
    }
    pub fn search_hint(&self) -> String {
        format!("Search with {} or enter address", self.search_name())
    }
    pub fn search_name(&self) -> &'static str {
        ENGINES[self.search].0
    }
    pub fn search_term(&self, url: &Url) -> Option<String> {
        let (_, address, key) = ENGINES[self.search];
        let provider = Url::parse(address).ok()?;
        if url.origin() != provider.origin() || url.path() != provider.path() {
            return None;
        }
        url.query_pairs()
            .find(|(name, value)| name == key && !value.trim().is_empty())
            .map(|(_, value)| value.into_owned())
    }
    pub fn remember_address_choice(&mut self, url: &str) {
        let previous = self.address_choices.iter().position(|(key, _)| key == url);
        let count = previous.map_or(0, |index| self.address_choices.remove(index).1);
        self.address_choices
            .insert(0, (url.to_owned(), count.saturating_add(1)));
        self.address_choices.truncate(512);
        self.address_titles
            .retain(|url, _| self.address_choices.iter().any(|(chosen, _)| chosen == url));
    }
    pub fn palette(&self) -> crate::theme::Palette {
        use crate::theme::*;
        match self.toolbar_theme {
            1 => DARK,
            2 => LIGHT,
            3.. => self.active_theme().map_or(SILENTFOX, |theme| {
                if self.appearance == 2 {
                    theme.dark_palette.unwrap_or(theme.palette)
                } else {
                    theme.palette
                }
            }),
            _ => SILENTFOX,
        }
    }
    pub fn query(&self, term: &str) -> Url {
        let (_, endpoint, parameter) = ENGINES[self.search];
        let mut url = Url::parse(endpoint).unwrap();
        url.query_pairs_mut().append_pair(parameter, term);
        url
    }
    pub fn active_theme(&self) -> Option<&crate::theme::Imported> {
        let index = self.toolbar_theme.checked_sub(3)?;
        self.imported_theme
            .iter()
            .chain(&self.theme_library)
            .nth(index)
    }
    pub fn add_theme(&mut self, imported: crate::theme::Imported) {
        self.migrate_theme();
        if let Some(index) = self
            .theme_library
            .iter()
            .position(|theme| theme.archive == imported.archive)
        {
            self.toolbar_theme = 3 + index;
            return;
        }
        if self.theme_library.len() >= 64 {
            self.theme_library.remove(0);
        }
        self.theme_library.push(imported);
        self.toolbar_theme = 2 + self.theme_library.len();
    }
    pub fn remove_active_theme(&mut self) {
        if self.active_theme().is_some() {
            self.migrate_theme();
            self.theme_library.remove(self.toolbar_theme - 3);
            self.toolbar_theme = 0;
        }
    }
    pub fn should_remember_history(&self) -> bool {
        match self.history_mode {
            1 => false,
            2 => self.remember_browsing_history,
            _ => true,
        }
    }
    pub fn retention_days(&self) -> u32 {
        match self.history_retention {
            1 => 30,
            2 => 90,
            3 => 180,
            4 => 365,
            _ => 0,
        }
    }
    pub fn close_cleanup(&self) -> (bool, bool, bool, bool) {
        match self.history_mode {
            1 => (true, true, true, true),
            2 if self.clear_on_close => (
                self.clear_on_close_history,
                self.clear_on_close_cookies,
                self.clear_on_close_cache,
                self.clear_on_close_downloads,
            ),
            _ => (false, false, false, false),
        }
    }
    fn migrate_theme(&mut self) {
        if let Some(old) = self.imported_theme.take() {
            self.theme_library.insert(0, old);
        }
    }
}
pub const CATEGORIES: [&str; 5] = ["General", "Home", "Search", "Privacy & Security", "Themes"];
pub const THEME: usize = 17;
pub const BROWSE_THEMES: usize = 18;
pub const HOME_PAGE: usize = 19;
pub const IMPORT_THEME: usize = 21;
pub const REMOVE_THEME: usize = 22;
pub const RESTORE_SESSIONS: usize = 23;
pub const SHORTCUT_SETTINGS: usize = 24;
pub const SAVED_LOGINS: usize = 25;
pub const CLEAR_DATA: usize = 26;
pub const HTTPS_ONLY: usize = 27;
pub const ISOLATE_SITES: usize = 28;
pub const DNS: usize = 29;
pub const INSTALL_VPN: usize = 30;
pub const SHOW_VPN: usize = 31;
pub const RIVATUNER: usize = 32;
pub const HISTORY_MODE: usize = 33;
pub const HISTORY_RETENTION: usize = 34;
pub const CLEAR_ON_CLOSE: usize = 35;
pub const MANAGE_SITE_DATA: usize = 36;
pub const THEME_BANNERS: usize = 37;
pub const SHOW_WEATHER: usize = 38;
pub const SHOW_WALLPAPER: usize = 39;
pub const CHOICE_SEPARATOR: &str = "   ·   ";
pub const LABELS: [&str; 40] = [
    "Default zoom",
    "Website appearance",
    "Bookmarks toolbar",
    "Show shortcuts",
    "Recent sites in shortcuts",
    "Default search engine",
    "SilentFox Suggest",
    "Tracking prevention",
    "Form autofill",
    "Offer to save passwords",
    "", // Keep the legacy settings indices stable.
    "", // Keep legacy setting indices stable.
    "",
    "Location requests",
    "Camera requests",
    "Microphone requests",
    "Notification requests",
    "Browser theme",
    "Search Firefox themes",
    "Homepage",
    "Inline address autocomplete",
    "Import Firefox theme",
    "Remove active imported theme",
    "Open previous windows and tabs",
    "Keyboard shortcuts",
    "Saved passwords",
    "Clear history & browsing data",
    "HTTPS-only mode",
    "Block third-party cookies",
    "Secure DNS",
    "Install 1-Click VPN",
    "VPN toolbar button",
    "Allow RivaTuner compatibility",
    "History",
    "Keep browsing history",
    "Clear history when SilentFox closes",
    "Manage cookies & site data",
    "Animated theme banners",
    "New Tab weather widget",
    "New Tab wallpaper",
];
pub const GROUP: [usize; 40] = [
    0, 4, 0, 1, 1, 2, 2, 3, 3, 3, 1, 0, 0, 3, 3, 3, 3, 4, 4, 1, 2, 4, 4,
    0, 0, 3, 3, 3, 3, 3, 3, 3, 0, 3, 3, 3, 3, 4, 1, 1,
];
pub fn theme_choices(prefs: &Prefs) -> Vec<String> {
    let mut themes = ["SilentFox", "Dark", "Light"].map(String::from).to_vec();
    themes.extend(
        prefs
            .imported_theme
            .iter()
            .chain(&prefs.theme_library)
            .map(|theme| theme.name.clone()),
    );
    themes
}
pub fn field_caption(prefs: &Prefs, field: usize) -> String {
    let label = LABELS[field];
    let value = match field {
        THEME => theme_choices(prefs)
            .get(prefs.toolbar_theme)
            .cloned()
            .unwrap_or_else(|| "SilentFox".into()),
        IMPORT_THEME | BROWSE_THEMES | REMOVE_THEME | SHORTCUT_SETTINGS | SAVED_LOGINS | CLEAR_DATA | INSTALL_VPN | MANAGE_SITE_DATA => return label.into(),
        CLEAR_ON_CLOSE => {
            if prefs.history_mode == 1 {
                return format!("{label}{CHOICE_SEPARATOR}Always (Never remember)");
            }
            if !prefs.clear_on_close {
                return format!("{label}{CHOICE_SEPARATOR}Off");
            }
            let mut parts = Vec::new();
            if prefs.clear_on_close_history {
                parts.push("History");
            }
            if prefs.clear_on_close_cookies {
                parts.push("Cookies");
            }
            if prefs.clear_on_close_cache {
                parts.push("Cache");
            }
            if prefs.clear_on_close_downloads {
                parts.push("Downloads");
            }
            if parts.is_empty() {
                format!("{label}{CHOICE_SEPARATOR}On")
            } else {
                format!("{label}{CHOICE_SEPARATOR}{}", parts.join(", "))
            }
        }
        HOME_PAGE => prefs.home_url.clone().unwrap_or_else(|| "SilentFox Home".into()),
        _ => choices(field)[index(prefs, field)].clone(),
    };
    format!("{label}{CHOICE_SEPARATOR}{value}")
}
pub fn choices(i: usize) -> Vec<String> {
    match i {
        0 => ZOOMS.iter().map(|n| format!("{n}%")).collect(),
        1 => ["System", "Light", "Dark"].map(String::from).to_vec(),
        5 => ENGINES
            .iter()
            .map(|(name, _, _)| (*name).to_owned())
            .collect(),
        13..=16 => ["Use site permissions", "Block requests"]
            .map(String::from)
            .to_vec(),
        7 => ["Basic", "Balanced", "Strict"].map(String::from).to_vec(),
        DNS => [
            "Off",
            "On (Cloudflare)",
            "On (Google)",
            "On (AdGuard)",
            "On (Quad9)",
            "On (OpenDNS)",
        ]
        .map(String::from)
        .to_vec(),
        SHOW_VPN => ["Hide", "Show"].map(String::from).to_vec(),
        RIVATUNER => ["Disabled", "Enabled"].map(String::from).to_vec(),
        HISTORY_MODE => [
            "Remember history",
            "Never remember history",
            "Use custom settings",
        ]
        .map(String::from)
        .to_vec(),
        HISTORY_RETENTION => [
            "Forever",
            "30 days",
            "90 days",
            "180 days",
            "1 year",
        ]
        .map(String::from)
        .to_vec(),
        _ => ["Off", "On"].map(String::from).to_vec(),
    }
}
pub fn index(p: &Prefs, i: usize) -> usize {
    match i {
        0 => p.zoom,
        1 => p.appearance,
        2 => p.bookmarks_bar as usize,
        3 => p.shortcut_rows,
        4 => p.recent_tiles as usize,
        5 => p.search,
        6 => p.suggestions as usize,
        7 => p.tracking,
        8 => p.autofill as usize,
        9 => p.passwords as usize,
        11 => p.pinch_zoom as usize,
        12 => p.swipe_navigation as usize,
        20 => p.inline_completion as usize,
        RESTORE_SESSIONS => p.restore_sessions as usize,
        HTTPS_ONLY => p.https_only as usize,
        ISOLATE_SITES => p.isolate_sites as usize,
        DNS => p.secure_dns,
        SHOW_VPN => p.show_vpn_button as usize,
        RIVATUNER => p.rivatuner_compatibility as usize,
        HISTORY_MODE => p.history_mode,
        HISTORY_RETENTION => p.history_retention,
        THEME_BANNERS => p.show_theme_banners as usize,
        SHOW_WEATHER => p.show_weather as usize,
        SHOW_WALLPAPER => p.show_wallpaper as usize,
        _ => p.blocked_permissions[i - 13] as usize,
    }
}
pub fn set(p: &mut Prefs, i: usize, v: usize) {
    match i {
        0 => p.zoom = v,
        1 => p.appearance = v,
        2 => p.bookmarks_bar = v != 0,
        3 => p.shortcut_rows = v.min(1),
        4 => p.recent_tiles = v != 0,
        5 => p.search = v,
        6 => p.suggestions = v != 0,
        7 => p.tracking = v,
        8 => p.autofill = v != 0,
        9 => p.passwords = v != 0,
        11 => p.pinch_zoom = v != 0,
        12 => p.swipe_navigation = v != 0,
        20 => p.inline_completion = v != 0,
        RESTORE_SESSIONS => p.restore_sessions = v != 0,
        HTTPS_ONLY => p.https_only = v != 0,
        ISOLATE_SITES => p.isolate_sites = v != 0,
        DNS => p.secure_dns = v,
        SHOW_VPN => p.show_vpn_button = v != 0,
        RIVATUNER => p.rivatuner_compatibility = v != 0,
        HISTORY_MODE => {
            p.history_mode = v.min(2);
            if p.history_mode == 0 {
                p.remember_browsing_history = true;
            }
        }
        HISTORY_RETENTION => p.history_retention = v.min(4),
        THEME_BANNERS => p.show_theme_banners = v != 0,
        SHOW_WEATHER => p.show_weather = v != 0,
        SHOW_WALLPAPER => p.show_wallpaper = v != 0,
        _ => p.blocked_permissions[i - 13] = v != 0,
    }
}

#[cfg(test)]
#[test]
fn rivatuner_defaults_to_disabled_and_saves_both_choices() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(index(&Prefs::load(dir.path()).unwrap(), RIVATUNER), 0);
    fs::write(dir.path().join("silentfox-settings.json"), "{}").unwrap();
    let prefs = Prefs::load(dir.path()).unwrap();
    assert_eq!(
        field_caption(&prefs, RIVATUNER),
        "Allow RivaTuner compatibility   ·   Disabled",
    );
    for value in [1, 0] {
        Prefs::update(dir.path(), |prefs| set(prefs, RIVATUNER, value)).unwrap();
        let prefs = Prefs::load(dir.path()).unwrap();
        assert_eq!(index(&prefs, RIVATUNER), value);
    }
}

#[cfg(test)]
#[test]
fn secure_dns_defaults_to_on_and_saves_choices() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = Prefs::load(dir.path()).unwrap();
    assert_eq!(index(&prefs, DNS), 3);
    assert_eq!(field_caption(&prefs, DNS), "Secure DNS   ·   On (AdGuard)");
    for (value, expected) in [
        (0, "Secure DNS   ·   Off"),
        (1, "Secure DNS   ·   On (Cloudflare)"),
        (2, "Secure DNS   ·   On (Google)"),
        (3, "Secure DNS   ·   On (AdGuard)"),
        (4, "Secure DNS   ·   On (Quad9)"),
        (5, "Secure DNS   ·   On (OpenDNS)"),
    ] {
        Prefs::update(dir.path(), |prefs| set(prefs, DNS, value)).unwrap();
        let prefs = Prefs::load(dir.path()).unwrap();
        assert_eq!(index(&prefs, DNS), value);
        assert_eq!(field_caption(&prefs, DNS), expected);
    }
}
