use crate::{
    document::{Block, Page, Style},
    extensions::Addons,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{io::Write, sync::Arc, time::Duration};
use tempfile::NamedTempFile;
use url::Url;

const SITE: &str = "https://addons.mozilla.org";
const MAX_FILE: u64 = 16 << 20;
const PAGE_SIZE: usize = 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub name: String,
    pub version: String,
    pub author: String,
    pub permissions: Vec<String>,
    pub guid: String,
    pub listing: Url,
    pub publisher_repo: Option<String>,
    pub is_theme: bool,
    file: Url,
    hash: String,
    size: u64,
}

fn trusted(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("addons.mozilla.org")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn clean(s: &str, limit: usize) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .take(limit)
        .collect()
}

fn label(v: &Value, limit: usize) -> String {
    clean(
        v.as_str()
            .or_else(|| v["en-US"].as_str())
            .or_else(|| v.as_object()?.values().find_map(Value::as_str))
            .unwrap_or(""),
        limit,
    )
}
impl Offer {
    pub fn package_hash(&self) -> &str {
        &self.hash
    }
}
fn publisher_repo(v: &Value) -> Option<String> {
    // Only the publisher's own homepage, never search results or third-party mirrors.
    let homepage = label(&v["homepage"]["url"], 2048);
    let url = Url::parse(&homepage).ok()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    if v["guid"] == "addon@darkreader.org" && url.as_str() == "https://darkreader.org/" {
        return Some("darkreader/darkreader".into());
    }
    if url.host_str() != Some("github.com") {
        return None;
    }
    let repo = url.path().trim_matches('/');
    let (owner, project) = repo.split_once('/')?;
    if ![owner, project].iter().all(|s| {
        !s.is_empty()
            && *s != "."
            && *s != ".."
            && s.bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.'))
    }) {
        return None;
    }
    Some(repo.to_owned())
}
fn slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 180
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
}

pub fn search_url(query: &str, page: u32) -> Url {
    search_url_for(query, page, false)
}
pub fn theme_search_url(query: &str) -> Url {
    search_url_for(query, 1, true)
}
fn search_url_for(query: &str, page: u32, themes: bool) -> Url {
    let mut u = Url::parse(&format!("{SITE}/en-US/firefox/search/")).unwrap();
    u.query_pairs_mut()
        .append_pair("q", query)
        .append_pair("type", if themes { "statictheme" } else { "extension" });
    if page > 1 {
        u.query_pairs_mut().append_pair("page", &page.to_string());
    }
    u
}
pub fn home() -> Url {
    Url::parse(&format!("{SITE}/en-US/firefox/")).unwrap()
}
pub fn is_listing(url: &Url) -> bool {
    if !trusted(url) {
        return false;
    }
    let segments: Vec<_> = url.path().trim_matches('/').split('/').collect();
    match segments.as_slice() {
        ["firefox", "addon", s] | [_, "firefox", "addon", s] => slug(s),
        _ => false,
    }
}
fn listing(s: &str) -> Url {
    Url::parse(&format!("{SITE}/en-US/firefox/addon/{s}/")).unwrap()
}

fn json(agent: &ureq::Agent, url: Url, addons: &Addons) -> Result<Value, String> {
    if !trusted(&url) || addons.blocked(&url) {
        return Err("Catalog request blocked.".into());
    }
    let mut res = agent
        .get(url.as_str())
        .header("Accept", "application/json")
        .call()
        .map_err(|e| format!("Mozilla Add-ons: {e}"))?;
    if !res.status().is_success() {
        return Err("Mozilla Add-ons returned an unexpected response.".into());
    }
    let bytes = res
        .body_mut()
        .with_config()
        .limit(2 << 20)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid response from Mozilla Add-ons.".into())
}
pub fn listing_for_id(id: &str, addons: &Addons) -> Result<Url, String> {
    let mut api = Url::parse(&format!("{SITE}/api/v5/addons/addon/")).unwrap();
    api.path_segments_mut()
        .unwrap()
        .pop_if_empty()
        .push(id)
        .push("");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    let v = json(&agent, api, addons)?;
    if v["guid"] != id {
        return Err("No matching Firefox Add-ons listing was found.".into());
    }
    v["slug"]
        .as_str()
        .filter(|s| slug(s))
        .map(listing)
        .ok_or_else(|| "No Firefox Add-ons listing is available.".into())
}
fn row(page: &mut Page, text: impl Into<String>, style: Style) {
    page.blocks.push(Block {
        text: text.into(),
        style,
        ..Default::default()
    })
}
fn available(v: &Value) -> bool {
    matches!(v["type"].as_str(), Some("extension" | "statictheme"))
        && v["status"] == "public"
        && v["is_disabled"] == false
        && v["current_version"]["file"]["status"] == "public"
}
fn offer(v: &Value) -> Result<Offer, String> {
    if !available(v) {
        return Err("This extension is unavailable.".into());
    }
    let version = &v["current_version"];
    let f = &version["file"];
    let file = Url::parse(f["url"].as_str().ok_or("Missing package URL.")?)
        .map_err(|_| "Invalid package URL.")?;
    let size = f["size"].as_u64().ok_or("Unknown package size.")?;
    let hash = f["hash"]
        .as_str()
        .and_then(|s| s.strip_prefix("sha256:"))
        .ok_or("Missing SHA-256 digest.")?
        .to_ascii_lowercase();
    if !trusted(&file)
        || !file.path().starts_with("/firefox/downloads/file/")
        || !file.path().ends_with(".xpi")
        || size == 0
        || size > MAX_FILE
        || hash.len() != 64
        || !hash.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(
            "This download exceeds SilentFox’s limits or lacks verified Mozilla package metadata."
                .into(),
        );
    }
    let addon_slug = v["slug"]
        .as_str()
        .filter(|s| slug(s))
        .ok_or("Invalid listing address.")?;
    Ok(Offer {
        is_theme: v["type"] == "statictheme",
        listing: listing(addon_slug),
        publisher_repo: publisher_repo(v),
        name: label(&v["name"], 140),
        guid: v["guid"]
            .as_str()
            .ok_or("Missing extension ID.")?
            .to_owned(),
        version: label(&version["version"], 64),
        author: v["authors"]
            .as_array()
            .and_then(|a| a.first())
            .map(|a| label(&a["name"], 100))
            .unwrap_or_default(),
        permissions: ["permissions", "host_permissions"]
            .iter()
            .filter_map(|k| f[*k].as_array())
            .flatten()
            .filter_map(Value::as_str)
            .map(|p| clean(p, 256))
            .collect(),
        file,
        hash,
        size,
    })
}
pub fn download(o: &Offer, addons: &Addons) -> Result<NamedTempFile, String> {
    if !trusted(&o.file) || addons.blocked(&o.file) {
        return Err("Package download blocked.".into());
    }
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(30)))
        .build()
        .into();
    let mut response = agent
        .get(o.file.as_str())
        .call()
        .map_err(|e| format!("XPI download failed: {e}"))?;
    if !response.status().is_success() {
        return Err("Unexpected XPI download response.".into());
    }
    let bytes = response
        .body_mut()
        .with_config()
        .limit(o.size)
        .read_to_vec()
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 != o.size || format!("{:x}", Sha256::digest(&bytes)) != o.hash {
        return Err("The package did not match Mozilla’s published SHA-256 digest or size.".into());
    }
    let mut temp = NamedTempFile::new().map_err(|e| e.to_string())?;
    temp.write_all(&bytes).map_err(|e| e.to_string())?;
    temp.flush().map_err(|e| e.to_string())?;
    Ok(temp)
}

fn query(
    agent: &ureq::Agent,
    addons: &Addons,
    q: &str,
    p: u32,
    limit: usize,
    themes: bool,
) -> Result<Value, String> {
    let mut api = Url::parse(&format!("{SITE}/api/v5/addons/search/")).unwrap();
    api.query_pairs_mut()
        .append_pair("app", "firefox")
        .append_pair("type", if themes { "statictheme" } else { "extension" })
        .append_pair("lang", "en-US")
        .append_pair("page_size", &limit.to_string())
        .append_pair("page", &p.to_string());
    if q.is_empty() {
        api.query_pairs_mut().append_pair("sort", "users");
    } else {
        api.query_pairs_mut().append_pair("q", &q);
    }
    json(agent, api, addons)
}
pub fn find_offers(term: &str, addons: &Addons) -> Result<Vec<Offer>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(25)))
        .build()
        .into();
    let v = query(&agent, addons, term, 1, 25, false)?;
    Ok(v["results"]
        .as_array()
        .ok_or("Invalid Mozilla search results.")?
        .iter()
        .filter_map(|a| offer(a).ok())
        .collect())
}
pub fn page(url: &Url, agent: &ureq::Agent, addons: &Addons) -> Option<Result<Page, String>> {
    if !trusted(url) {
        return None;
    }
    let segments: Vec<_> = url
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let path = match segments.as_slice() {
        [locale, "firefox", tail @ ..] if locale.len() <= 12 => tail,
        ["firefox", tail @ ..] => tail,
        [] => &[],
        _ => return None,
    };
    let mut page = Page {
        catalog: true,
        ..Default::default()
    };
    match path {
        [] | ["extensions"] => {
            row(&mut page, "Firefox Browser Add-ons", Style::Heading);
            row(
                &mut page,
                "Search Mozilla’s catalog for Firefox extensions.",
                Style::Text,
            );
            row(
                &mut page,
                "Browse popular extensions",
                Style::Link(Arc::new(search_url("", 1))),
            );
            Some(Ok(page))
        }
        ["search"] => Some((|| {
            let themes = url
                .query_pairs()
                .any(|(key, value)| key == "type" && value == "statictheme");
            let q = url
                .query_pairs()
                .find(|(k, _)| k == "q")
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default();
            if q.chars().count() > 100 {
                return Err("Search terms are limited to 100 characters.".into());
            }
            let p = url
                .query_pairs()
                .find(|(k, _)| k == "page")
                .and_then(|(_, v)| v.parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 1000);
            let v = query(agent, addons, &q, p, PAGE_SIZE, themes)?;
            row(
                &mut page,
                if q.is_empty() {
                    if themes {
                        "Popular Firefox themes".into()
                    } else {
                        "Popular Firefox extensions".into()
                    }
                } else {
                    format!("Search results for “{}”", clean(&q, 100))
                },
                Style::Heading,
            );
            let list = v["results"].as_array().ok_or("Missing search results.")?;
            let mut count = 0;
            for addon in list.iter().filter(|a| available(a)) {
                let Some(sl) = addon["slug"].as_str().filter(|s| slug(s)) else {
                    continue;
                };
                row(
                    &mut page,
                    label(&addon["name"], 140),
                    Style::Link(Arc::new(listing(sl))),
                );
                row(&mut page, label(&addon["summary"], 220), Style::Text);
                count += 1;
            }
            if count == 0 {
                row(
                    &mut page,
                    "No available extensions matched this search.",
                    Style::Text,
                )
            }
            if p > 1 {
                row(
                    &mut page,
                    "Previous results",
                    Style::Link(Arc::new(search_url_for(&q, p - 1, themes))),
                )
            }
            if !v["next"].is_null() && p < 1000 {
                row(
                    &mut page,
                    "Next results",
                    Style::Link(Arc::new(search_url_for(&q, p + 1, themes))),
                )
            }
            Ok(page)
        })()),
        ["addon", sl] | ["downloads", "latest", sl, "latest.xpi"] if slug(sl) => Some((|| {
            let v = json(
                agent,
                Url::parse(&format!("{SITE}/api/v5/addons/addon/{sl}/?lang=en-US")).unwrap(),
                addons,
            )?;
            row(&mut page, label(&v["name"], 140), Style::Heading);
            row(&mut page, label(&v["summary"], 512), Style::Text);
            match offer(&v) {
                Ok(o) => {
                    row(
                        &mut page,
                        format!("{}   ·   Version {}", o.author, o.version),
                        Style::Text,
                    );
                    page.offer = Some(Arc::new(o));
                    row(
                        &mut page,
                        "Open the Mozilla listing to review this add-on in SilentFox.",
                        Style::Text,
                    );
                }
                Err(e) => row(&mut page, e, Style::Text),
            }
            Ok(page)
        })()),
        _ => None,
    }
}
