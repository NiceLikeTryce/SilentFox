use crate::{destination, extensions::Addons};
use scraper::{ElementRef, Html, Selector};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use url::Url;
pub type Assets = HashMap<ego_tree::NodeId, String>;

fn target(el: ElementRef<'_>, base: &Url, origin: &Url) -> Option<(Url, &'static str)> {
    if el.attr("integrity").is_some() || el.attr("disabled").is_some() {
        return None;
    }
    let (path, kind) = match el.value().name() {
        "script"
            if matches!(
                el.attr("type").unwrap_or(""),
                "" | "text/javascript" | "application/javascript"
            ) =>
        {
            (el.attr("src")?, "script")
        }
        "link"
            if el.attr("rel")?.eq_ignore_ascii_case("stylesheet") && el.attr("media").is_none() =>
        {
            (el.attr("href")?, "stylesheet")
        }
        _ => return None,
    };
    let target = destination(path, Some(base)).ok()?;
    (target.origin() == origin.origin()).then_some((target, kind))
}
pub fn load(
    dom: &Html,
    url: &Url,
    addons: &Addons,
    agent: &ureq::Agent,
    styles: bool,
    scripts: bool,
) -> Assets {
    let mut assets = Assets::new();
    let mut base = url.clone();
    if let Some(el) = dom.select(&Selector::parse("base[href]").unwrap()).next() {
        let Ok(resolved) = destination(el.attr("href").unwrap(), Some(url)) else {
            return assets;
        };
        base = resolved;
    }
    let deadline = Instant::now() + Duration::from_secs(6);
    let mut attempts = 0;
    for el in dom.select(&Selector::parse("script[src],link[href]").unwrap()) {
        let Some((asset, kind)) = target(el, &base, url) else {
            continue;
        };
        if (kind == "script" && !scripts) || (kind == "stylesheet" && !styles) {
            continue;
        }
        if addons.network_blocked(&asset, url, kind) || addons.host_blocked(&asset) {
            continue;
        }
        let Some(left) = deadline.checked_duration_since(Instant::now()) else {
            break;
        };
        if attempts >= 4 {
            break;
        }
        attempts += 1;
        let Ok(mut res) = agent
            .get(&asset[..url::Position::AfterQuery])
            .config()
            .timeout_global(Some(left))
            .build()
            .call()
        else {
            continue;
        };
        if !res.status().is_success() {
            continue;
        }
        let mime = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()
            .unwrap_or("")
            .trim();
        if !matches!(
            (kind, mime),
            ("script", "text/javascript" | "application/javascript") | ("stylesheet", "text/css")
        ) {
            continue;
        }
        if let Ok(body) = res
            .body_mut()
            .with_config()
            .limit(if kind == "stylesheet" { 262144 } else { 65536 })
            .read_to_string()
        {
            assets.insert(el.id(), body);
        }
    }
    assets
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_requests_respect_origin_type_and_integrity() {
        let dom=Html::parse_document("<script src='/ok'></script><script src='//other.test/x'></script><script integrity='abc' src='/x'></script><link rel='preload' href='/x'><link rel='stylesheet' href='/style'>");
        let url = Url::parse("https://site.test/").unwrap();
        let paths = dom
            .select(&Selector::parse("script,link").unwrap())
            .filter_map(|e| target(e, &url, &url).map(|(u, k)| (u.path().to_owned(), k)))
            .collect::<Vec<_>>();
        assert_eq!(
            paths,
            vec![("/ok".into(), "script"), ("/style".into(), "stylesheet")]
        );
    }
}
