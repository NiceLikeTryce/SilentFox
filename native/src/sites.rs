use crate::{
    destination,
    document::{Block, Page, Style},
};
use scraper::{Html, Selector};
use serde_json::Value;
use std::{collections::HashSet, sync::Arc};
use url::Url;

#[derive(Clone)]
pub struct SearchForm {
    action: Url,
    field: String,
    hidden: Vec<(String, String)>,
    pub prompt: String,
    pub value: String,
}
impl SearchForm {
    pub fn submit(&self, text: &str) -> Url {
        let mut url = self.action.clone();
        url.set_query(None);
        url.set_fragment(None);
        {
            let mut params = url.query_pairs_mut();
            for (k, v) in &self.hidden {
                params.append_pair(k, v);
            }
            params.append_pair(&self.field, text);
        }
        url
    }
    fn known(action: &str, key: &str, label: &str, url: &Url) -> Self {
        Self {
            action: Url::parse(action).expect("fixed HTTPS search endpoint"),
            field: key.into(),
            hidden: Vec::new(),
            prompt: label.into(),
            value: url
                .query_pairs()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.into_owned())
                .unwrap_or_default(),
        }
    }
}
pub fn base_url(dom: &Html, url: &Url) -> Url {
    dom.select(&Selector::parse("base[href]").unwrap())
        .next()
        .and_then(|e| destination(e.attr("href")?, Some(url)).ok())
        .unwrap_or_else(|| url.clone())
}
pub fn search_form(dom: &Html, url: &Url, base: &Url) -> Option<SearchForm> {
    let fields = Selector::parse("input[name],textarea[name]").unwrap();
    for form in dom.select(&Selector::parse("form").unwrap()) {
        if !form
            .attr("method")
            .unwrap_or("get")
            .eq_ignore_ascii_case("get")
        {
            continue;
        }
        let action = match form.attr("action").filter(|a| !a.is_empty()) {
            None => url.clone(),
            Some(a) => match destination(a, Some(base)) {
                Ok(u) => u,
                Err(_) => continue,
            },
        };
        if action.origin() != url.origin() {
            continue;
        }
        let mut query = None;
        let mut hidden = vec![];
        let mut unsupported = false;
        for e in form.select(&fields) {
            if e.attr("disabled").is_some() {
                continue;
            }
            let name = e.attr("name").unwrap_or("");
            let kind = e.attr("type").unwrap_or("text").to_ascii_lowercase();
            match kind.as_str() {
                "hidden" => {
                    hidden.push((name.to_owned(), e.attr("value").unwrap_or("").to_owned()))
                }
                "search" | "text"
                    if query.is_none()
                        && (kind == "search"
                            || matches!(
                                name,
                                "q" | "query"
                                    | "s"
                                    | "search"
                                    | "search_query"
                                    | "keyword"
                                    | "keywords"
                            )) =>
                {
                    let value = if e.value().name() == "textarea" {
                        e.text().collect()
                    } else {
                        e.attr("value").unwrap_or("").into()
                    };
                    query = Some((name.to_owned(), value))
                }
                "submit" | "button" => {}
                _ => unsupported = true,
            }
        }
        if unsupported {
            continue;
        }
        if let Some((field, value)) = query {
            return Some(SearchForm {
                action,
                field,
                value,
                hidden,
                prompt: format!("Search {}", url.host_str().unwrap_or("this site")),
            });
        }
    }
    None
}
fn block(text: impl Into<String>, style: Style) -> Block {
    Block {
        text: text.into(),
        style,
        ..Default::default()
    }
}
fn video_id(s: &str) -> bool {
    s.len() == 11
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
fn caption(v: &Value) -> String {
    if let Some(t) = v["simpleText"].as_str().or(v["content"].as_str()) {
        return t.into();
    }
    v["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| r["text"].as_str())
        .collect()
}
fn videos(v: &Value, depth: usize, seen: &mut HashSet<String>, out: &mut Vec<Block>) {
    if depth > 60 || seen.len() >= 50 {
        return;
    }
    let entry = if let Some(r) = v.get("videoRenderer") {
        Some((&r["videoId"], caption(&r["title"])))
    } else if let Some(r) = v
        .get("lockupViewModel")
        .filter(|r| r["contentType"] == "LOCKUP_CONTENT_TYPE_VIDEO")
    {
        Some((
            &r["contentId"],
            caption(&r["metadata"]["lockupMetadataViewModel"]["title"]),
        ))
    } else {
        None
    };
    if let Some((id, title)) = entry {
        if let Some(id) = id.as_str().filter(|s| video_id(s)) {
            if !title.trim().is_empty() && seen.insert(id.to_owned()) {
                let url = Url::parse(&format!("https://www.youtube.com/watch?v={id}")).unwrap();
                out.push(block(title, Style::Link(Arc::new(url))));
            }
        }
        return;
    }
    match v {
        Value::Array(a) => {
            for child in a {
                videos(child, depth + 1, seen, out)
            }
        }
        Value::Object(o) => {
            for child in o.values() {
                videos(child, depth + 1, seen, out)
            }
        }
        _ => {}
    }
}
pub fn youtube(dom: &Html, url: &Url) -> Option<Page> {
    if !matches!(
        url.host_str(),
        Some("youtube.com" | "www.youtube.com" | "m.youtube.com")
    ) || !matches!(url.path(), "/" | "/results")
    {
        return None;
    }
    let mut page = Page::default();
    let form = SearchForm::known(
        "https://www.youtube.com/results",
        "search_query",
        "Search YouTube",
        url,
    );
    page.blocks.push(block(
        if form.value.is_empty() {
            "YouTube".into()
        } else {
            format!("YouTube results for “{}”", form.value)
        },
        Style::Heading,
    ));
    page.form = Some(form);
    let mut seen = HashSet::new();
    for el in dom.select(&Selector::parse("script").unwrap()) {
        for s in el.text() {
            let Some((_, json)) = s
                .split_once("var ytInitialData =")
                .or_else(|| s.split_once("var ytInitialData="))
            else {
                continue;
            };
            if let Some(Ok(data)) = serde_json::Deserializer::from_str(json.trim_start())
                .into_iter::<Value>()
                .next()
            {
                videos(&data["contents"], 0, &mut seen, &mut page.blocks);
            }
        }
    }
    if seen.is_empty() {
        page.blocks.push(block(
            if url.path() == "/results" {
                "YouTube returned no readable video results for this request."
            } else {
                "Search for a video to play in SilentFox."
            },
            Style::Text,
        ));
    }
    Some(page)
}
pub fn google(dom: &Html, url: &Url) -> Option<Page> {
    if !matches!(url.host_str(), Some("www.google.com" | "google.com"))
        || !matches!(url.path(), "/" | "/search")
    {
        return None;
    }
    let form = SearchForm::known("https://www.google.com/search", "q", "Search Google", url);
    if url.path() == "/search" {
        let retry =
            Selector::parse("a[href*='/httpservice/retry/enablejs'],meta[http-equiv='refresh']")
                .unwrap();
        let fallback = dom
            .select(&Selector::parse("noscript").unwrap())
            .any(|e| e.text().any(|t| t.contains("/httpservice/retry/enablejs")));
        if (fallback || dom.select(&retry).next().is_some())
            && dom.select(&Selector::parse("h3").unwrap()).next().is_none()
        {
            let mut p=Page::message("Google requires JavaScript verification for this request. SilentFox cannot yet complete that verification or display these results.");
            p.blocks.insert(0, block("Google Search", Style::Heading));
            p.form = Some(form);
            return Some(p);
        }
    }
    None
}
