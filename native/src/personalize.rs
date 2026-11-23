use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};
use url::Url;
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Shortcut {
    pub name: String,
    pub url: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub suggestions: bool,
    pub shortcut_rows: usize,
    pub bookmarks_bar: bool,
    pub search: usize,
    pub zoom: usize,
    pub appearance: usize,
    pub tracking: usize,
    pub autofill: bool,
    pub passwords: bool,
    pub recent_tiles: bool,
    pub home_search: bool,
    pub pinch_zoom: bool,
    pub swipe_navigation: bool,
    pub blocked_permissions: [bool; 4],
    pub shortcuts: Vec<Shortcut>,
    pub dismissed_shortcuts: Vec<String>,
}
pub const ZOOMS: [u32; 9] = [67, 80, 90, 100, 110, 125, 150, 175, 200];
// Positions are stored in cove-settings.json. Append new providers to preserve saved choices.
const ENGINES: [(&str, &str, &str); 5] = [
    ("DuckDuckGo", "https://duckduckgo.com/", "q"),
    ("Google", "https://www.google.com/search", "q"),
    ("Bing", "https://www.bing.com/search", "q"),
    ("Yahoo", "https://search.yahoo.com/search", "p"),
    ("Yandex", "https://yandex.com/search/", "text"),
];
impl Default for Prefs {
    fn default() -> Self {
        Self {
            suggestions: true,
            shortcut_rows: 2,
            bookmarks_bar: true,
            search: 0,
            zoom: 3,
            appearance: 0,
            tracking: 1,
            autofill: false,
            passwords: false,
            recent_tiles: true,
            home_search: true,
            pinch_zoom: true,
            swipe_navigation: true,
            blocked_permissions: [false; 4],
            dismissed_shortcuts: Vec::new(),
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
    pub fn load(dir: &Path) -> io::Result<Self> {
        match fs::read(dir.join("cove-settings.json")) {
            Ok(bytes) => {
                let p: Self = serde_json::from_slice(&bytes)?;
                if p.search >= ENGINES.len()
                    || p.zoom >= ZOOMS.len()
                    || p.appearance >= 3
                    || p.tracking >= 3
                    || p.shortcut_rows > 4
                    || p.shortcuts.len() > 64
                    || p.shortcuts
                        .iter()
                        .any(|s| cove_native::destination(&s.url, None).is_err())
                {
                    return Err(io::Error::other("Invalid Cove settings."));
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
            .open(dir.join("cove-settings.lock"))?;
        lock.lock()?;
        let mut p = Self::load(dir)?;
        change(&mut p);
        let temp = dir.join(format!("cove-settings-{}.tmp", std::process::id()));
        fs::write(&temp, serde_json::to_vec_pretty(&p)?)?;
        fs::rename(temp, dir.join("cove-settings.json"))?;
        Ok(p)
    }
    pub fn search_hint(&self) -> String {
        format!("Search {}", ENGINES[self.search].0)
    }
    pub fn query(&self, term: &str) -> Url {
        let (_, endpoint, parameter) = ENGINES[self.search];
        let mut url = Url::parse(endpoint).unwrap();
        url.query_pairs_mut().append_pair(parameter, term);
        url
    }
}
pub const CATEGORIES: [&str; 4] = ["General", "Home", "Search", "Privacy & Security"];
pub const LABELS: [&str; 17] = [
    "Default zoom",
    "Website appearance",
    "Bookmarks toolbar",
    "Shortcut rows",
    "Recent sites in shortcuts",
    "Default search engine",
    "Address bar autocomplete",
    "Tracking prevention",
    "Form autofill",
    "Offer to save passwords",
    "Web search on new tabs",
    "Pinch to zoom",
    "Swipe to navigate",
    "Location requests",
    "Camera requests",
    "Microphone requests",
    "Notification requests",
];
pub const GROUP: [usize; 17] = [0, 0, 0, 1, 1, 2, 2, 3, 3, 3, 1, 0, 0, 3, 3, 3, 3];
pub fn choices(i: usize) -> Vec<String> {
    match i {
        0 => ZOOMS.iter().map(|n| format!("{n}%")).collect(),
        1 => ["System", "Light", "Dark"].map(String::from).to_vec(),
        3 => ["Off", "1", "2", "3", "4"].map(String::from).to_vec(),
        5 => ENGINES
            .iter()
            .map(|(name, _, _)| (*name).to_owned())
            .collect(),
        13..=16 => ["Use site permissions", "Block requests"]
            .map(String::from)
            .to_vec(),
        7 => ["Basic", "Balanced", "Strict"].map(String::from).to_vec(),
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
        10 => p.home_search as usize,
        11 => p.pinch_zoom as usize,
        12 => p.swipe_navigation as usize,
        _ => p.blocked_permissions[i - 13] as usize,
    }
}
pub fn set(p: &mut Prefs, i: usize, v: usize) {
    match i {
        0 => p.zoom = v,
        1 => p.appearance = v,
        2 => p.bookmarks_bar = v != 0,
        3 => p.shortcut_rows = v,
        4 => p.recent_tiles = v != 0,
        5 => p.search = v,
        6 => p.suggestions = v != 0,
        7 => p.tracking = v,
        8 => p.autofill = v != 0,
        9 => p.passwords = v != 0,
        10 => p.home_search = v != 0,
        11 => p.pinch_zoom = v != 0,
        12 => p.swipe_navigation = v != 0,
        _ => p.blocked_permissions[i - 13] = v != 0,
    }
}
