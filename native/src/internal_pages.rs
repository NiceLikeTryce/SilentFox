use crate::{
    chrome,
    packages::Entry,
    personalize::{self, Prefs},
    privacy_stats,
    theme::{self, Palette},
    updater::UpdateStatus,
    webpackages,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InternalPage {
    Preferences,
    Addons,
}

fn bgr_to_hex(bgr: u32) -> String {
    let r = bgr & 0xff;
    let g = (bgr >> 8) & 0xff;
    let b = (bgr >> 16) & 0xff;
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn bgr_to_rgba(bgr: u32, alpha: f32) -> String {
    let r = bgr & 0xff;
    let g = (bgr >> 8) & 0xff;
    let b = (bgr >> 16) & 0xff;
    format!("rgba({r}, {g}, {b}, {alpha:.2})")
}

pub fn palette_css_vars(p: Palette) -> BTreeMap<String, String> {
    let dark = chrome::relative_luminance(p.panel) < 0.35;
    let sidebar = if dark {
        theme::mix(p.panel, 0x0000_0000, 14)
    } else {
        theme::mix(p.panel, 0x0000_0000, 4)
    };
    let box_bg = if dark {
        theme::mix(p.panel, p.panel_ink, 6)
    } else {
        0x00ff_ffff
    };
    let box_hover = if dark {
        theme::mix(p.panel, p.panel_ink, 11)
    } else {
        theme::mix(p.panel, p.panel_ink, 6)
    };
    let field = if dark {
        theme::mix(p.panel, p.panel_ink, 8)
    } else {
        0x00ff_ffff
    };
    let border = if dark {
        theme::mix(p.panel, p.panel_ink, 16)
    } else {
        theme::mix(p.panel, p.panel_ink, 16)
    };
    let border_strong = if dark {
        theme::mix(p.panel, p.panel_ink, 28)
    } else {
        theme::mix(p.panel, p.panel_ink, 28)
    };
    let muted = theme::mix(p.panel, p.panel_ink, 68);
    let accent = if chrome::relative_luminance(p.accent) < 0.12 && dark {
        0x00f4_8044 // bright cobalt fallback if theme accent is very dark
    } else {
        p.accent
    };
    let accent_hover = if dark {
        theme::mix(accent, 0x00ff_ffff, 14)
    } else {
        theme::mix(accent, 0x0000_0000, 12)
    };
    let accent_ink = if chrome::relative_luminance(accent) > 0.45 {
        0x0012_1218
    } else {
        0x00ff_ffff
    };
    let btn_bg = if dark {
        theme::mix(p.panel, p.panel_ink, 10)
    } else {
        theme::mix(p.panel, p.panel_ink, 7)
    };
    let btn_hover = if dark {
        theme::mix(p.panel, p.panel_ink, 16)
    } else {
        theme::mix(p.panel, p.panel_ink, 13)
    };
    let btn_active = if dark {
        theme::mix(p.panel, p.panel_ink, 22)
    } else {
        theme::mix(p.panel, p.panel_ink, 19)
    };

    let mut map = BTreeMap::new();
    map.insert("--sf-canvas".into(), bgr_to_hex(p.panel));
    map.insert("--sf-sidebar".into(), bgr_to_hex(sidebar));
    map.insert("--sf-box".into(), bgr_to_hex(box_bg));
    map.insert("--sf-box-hover".into(), bgr_to_hex(box_hover));
    map.insert("--sf-field".into(), bgr_to_hex(field));
    map.insert("--sf-border".into(), bgr_to_hex(border));
    map.insert("--sf-border-strong".into(), bgr_to_hex(border_strong));
    map.insert("--sf-text".into(), bgr_to_hex(p.panel_ink));
    map.insert("--sf-muted".into(), bgr_to_hex(muted));
    map.insert("--sf-accent".into(), bgr_to_hex(accent));
    map.insert("--sf-accent-hover".into(), bgr_to_hex(accent_hover));
    map.insert("--sf-accent-ink".into(), bgr_to_hex(accent_ink));
    map.insert("--sf-accent-soft".into(), bgr_to_rgba(accent, if dark { 0.16 } else { 0.12 }));
    map.insert("--sf-btn-bg".into(), bgr_to_hex(btn_bg));
    map.insert("--sf-btn-hover".into(), bgr_to_hex(btn_hover));
    map.insert("--sf-btn-active".into(), bgr_to_hex(btn_active));
    map.insert(
        "--sf-card-shadow".into(),
        if dark {
            "0 1px 4px rgba(0, 0, 0, 0.28)".into()
        } else {
            "0 1px 4px rgba(12, 12, 13, 0.08)".into()
        },
    );
    map.insert(
        "--sf-scheme".into(),
        if dark { "dark" } else { "light" }.into(),
    );
    map
}

fn default_downloads_display(prefs: &Prefs) -> String {
    if let Some(dir) = &prefs.downloads_dir {
        if !dir.trim().is_empty() {
            return dir.clone();
        }
    }
    std::env::var_os("USERPROFILE")
        .map(|u| {
            std::path::PathBuf::from(u)
                .join("Downloads")
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| "Downloads".into())
}

#[derive(Serialize)]
struct PrefsPayload<'a> {
    initial_category: &'a str,
    css: BTreeMap<String, String>,
    prefs: &'a Prefs,
    themes: Vec<String>,
    sleeping_tabs: usize,
    downloads_dir: String,
    vpn_available: bool,
    clear_on_close_label: String,
    privacy_stats: privacy_stats::PrivacyStatsSnapshot,
    update: &'a UpdateStatus,
    toast: Option<&'a str>,
}

pub fn preferences_state_json(
    prefs: &Prefs,
    initial_category: &str,
    sleeping_tabs: usize,
    update: &UpdateStatus,
    toast: Option<&str>,
) -> String {
    let payload = PrefsPayload {
        initial_category,
        css: palette_css_vars(theme::current()),
        prefs,
        themes: personalize::theme_choices(prefs),
        sleeping_tabs,
        downloads_dir: default_downloads_display(prefs),
        vpn_available: crate::proxy_switch::available(),
        clear_on_close_label: personalize::field_caption(prefs, personalize::CLEAR_ON_CLOSE),
        privacy_stats: privacy_stats::snapshot(),
        update,
        toast,
    };
    serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into())
}

pub fn render_preferences_html(
    nonce: &str,
    prefs: &Prefs,
    initial_category: &str,
    sleeping_tabs: usize,
    update: &UpdateStatus,
) -> String {
    let css = palette_css_vars(theme::current());
    let state_json = preferences_state_json(prefs, initial_category, sleeping_tabs, update, None);
    let mut html = include_str!("internal_preferences.html").to_owned();
    for (k, v) in &css {
        let placeholder = format!("__{}__", k.trim_start_matches("--").to_ascii_uppercase().replace('-', "_"));
        html = html.replace(&placeholder, v);
    }
    html = html.replace("__SF_NONCE__", nonce);
    html = html.replace("__SF_INITIAL_STATE__", &escape_script_json(&state_json));
    html
}

#[derive(Serialize)]
struct ExtItem {
    key: String,
    id: String,
    name: String,
    version: String,
    status: String,
    enabled: bool,
    has_options: bool,
    private_allowed: bool,
}

#[derive(Serialize)]
struct ThemePreview {
    frame: String,
    toolbar: String,
    selected: String,
    selected_ink: String,
    tab_ink: String,
    field: String,
    accent: String,
    layers: Vec<theme::PreviewLayer>,
}

#[derive(Serialize)]
struct ThemeCardItem {
    index: usize,
    name: String,
    active: bool,
    imported: bool,
    preview: ThemePreview,
}

#[derive(Serialize)]
struct RecommendationItem {
    name: &'static str,
    author: &'static str,
    summary: &'static str,
    rating: &'static str,
    url: &'static str,
    installed: bool,
}

#[derive(Serialize)]
struct AddonsPayload<'a> {
    initial_view: &'a str,
    css: BTreeMap<String, String>,
    extensions: Vec<ExtItem>,
    themes: Vec<ThemeCardItem>,
    recommendations: Vec<RecommendationItem>,
    show_theme_banners: bool,
    status: &'a str,
    busy: bool,
    private_window: bool,
    toast: Option<&'a str>,
}

fn preview_from(p: Palette, layers: Vec<theme::PreviewLayer>) -> ThemePreview {
    ThemePreview {
        frame: bgr_to_hex(p.frame),
        toolbar: bgr_to_hex(p.toolbar),
        selected: bgr_to_hex(p.selected),
        selected_ink: bgr_to_hex(p.selected_ink),
        tab_ink: bgr_to_hex(p.tab_ink),
        field: bgr_to_hex(p.field),
        accent: bgr_to_hex(p.accent),
        layers,
    }
}

pub fn addons_state_json(
    prefs: &Prefs,
    entries: &[Entry],
    initial_view: &str,
    status: &str,
    busy: bool,
    toast: Option<&str>,
) -> String {
    let extensions: Vec<ExtItem> = entries
        .iter()
        .map(|e| {
            let private_allowed = e.key == "web:ubo"
                || prefs.private_addons.iter().any(|k| k == &e.key || k == &e.id);
            ExtItem {
                key: e.key.clone(),
                id: e.id.clone(),
                name: e.name.clone(),
                version: e.version.clone(),
                status: e.status.clone(),
                enabled: e.enabled,
                has_options: webpackages::options_page(e).is_some(),
                private_allowed,
            }
        })
        .collect();

    let mut themes = vec![
        ThemeCardItem {
            index: 0,
            name: "SilentFox".into(),
            active: prefs.toolbar_theme == 0,
            imported: false,
            preview: preview_from(theme::SILENTFOX, Vec::new()),
        },
        ThemeCardItem {
            index: 1,
            name: "Dark".into(),
            active: prefs.toolbar_theme == 1,
            imported: false,
            preview: preview_from(theme::DARK, Vec::new()),
        },
        ThemeCardItem {
            index: 2,
            name: "Light".into(),
            active: prefs.toolbar_theme == 2,
            imported: false,
            preview: preview_from(theme::LIGHT, Vec::new()),
        },
    ];
    for (idx, imp) in prefs
        .imported_theme
        .iter()
        .chain(&prefs.theme_library)
        .enumerate()
    {
        let t_idx = 3 + idx;
        let dark = prefs.appearance == 2;
        let pal = if dark {
            imp.dark_palette.unwrap_or(imp.palette)
        } else {
            imp.palette
        };
        let layers = imp
            .archive
            .as_deref()
            .map(|key| theme::preview_layers(key, dark))
            .unwrap_or_default();
        themes.push(ThemeCardItem {
            index: t_idx,
            name: imp.name.clone(),
            active: prefs.toolbar_theme == t_idx,
            imported: true,
            preview: preview_from(pal, layers),
        });
    }

    let has_name = |needle: &str| {
        entries
            .iter()
            .any(|e| e.name.to_ascii_lowercase().contains(needle))
    };
    let recommendations = vec![
        RecommendationItem {
            name: "uBlock Origin",
            author: "Raymond Hill",
            summary: "Finally, an efficient wide-spectrum content blocker. Easy on CPU and memory.",
            rating: "4.8",
            url: "https://addons.mozilla.org/en-US/firefox/addon/ublock-origin/",
            installed: has_name("ublock"),
        },
        RecommendationItem {
            name: "Dark Reader",
            author: "Dark Reader Ltd",
            summary: "Dark mode for every website. Take care of your eyes with a crisp dark theme on any page.",
            rating: "4.7",
            url: "https://addons.mozilla.org/en-US/firefox/addon/darkreader/",
            installed: has_name("dark reader"),
        },
        RecommendationItem {
            name: "SponsorBlock for YouTube",
            author: "Ajay Ramachandran",
            summary: "Easily skip sponsors, intros, outros, and subscription reminders on YouTube videos.",
            rating: "4.9",
            url: "https://addons.mozilla.org/en-US/firefox/addon/sponsorblock/",
            installed: has_name("sponsorblock"),
        },
        RecommendationItem {
            name: "Bitwarden Password Manager",
            author: "Bitwarden Inc.",
            summary: "A secure and free open-source password manager for all of your devices.",
            rating: "4.8",
            url: "https://addons.mozilla.org/en-US/firefox/addon/bitwarden-password-manager/",
            installed: has_name("bitwarden"),
        },
        RecommendationItem {
            name: "Privacy Badger",
            author: "EFF Technologists",
            summary: "Automatically learns to block invisible trackers as you browse.",
            rating: "4.7",
            url: "https://addons.mozilla.org/en-US/firefox/addon/privacy-badger17/",
            installed: has_name("privacy badger"),
        },
    ];

    let payload = AddonsPayload {
        initial_view,
        css: palette_css_vars(theme::current()),
        extensions,
        themes,
        recommendations,
        show_theme_banners: prefs.show_theme_banners,
        status,
        busy,
        private_window: crate::private_window(),
        toast,
    };
    serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into())
}

pub fn render_addons_html(
    nonce: &str,
    prefs: &Prefs,
    entries: &[Entry],
    initial_view: &str,
    status: &str,
    busy: bool,
) -> String {
    let css = palette_css_vars(theme::current());
    let state_json = addons_state_json(prefs, entries, initial_view, status, busy, None);
    let mut html = include_str!("internal_addons.html").to_owned();
    for (k, v) in &css {
        let placeholder = format!("__{}__", k.trim_start_matches("--").to_ascii_uppercase().replace('-', "_"));
        html = html.replace(&placeholder, v);
    }
    html = html.replace("__SF_NONCE__", nonce);
    html = html.replace("__SF_INITIAL_STATE__", &escape_script_json(&state_json));
    html
}

fn escape_script_json(json: &str) -> String {
    json.replace("</", "<\\/")
}
