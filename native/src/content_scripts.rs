use serde_json::Value;
use std::{fs::File, io::Read};
use url::Url;
use zip::ZipArchive;

#[derive(Clone)]
struct Pattern {
    host: String,
    wildcard: bool,
    path: String,
}
impl Pattern {
    fn parse(s: &str) -> Result<Self, String> {
        let s = if s == "<all_urls>" { "*://*/*" } else { s };
        let (scheme, rest) = s
            .split_once("://")
            .ok_or("Invalid extension match pattern.")?;
        let (host, path) = rest.split_once('/').ok_or("Missing match path.")?;
        if !matches!(scheme, "https" | "*") {
            return Err(format!("Unsupported scheme in {s}"));
        }
        let wildcard = host == "*" || host.starts_with("*.");
        let host = if host == "*" {
            String::new()
        } else {
            let h = host.strip_prefix("*.").unwrap_or(host);
            if h.is_empty() || h.contains(['*', ':', '@']) {
                return Err("Invalid match host.".into());
            }
            url::Host::parse(h)
                .map_err(|_| "Invalid match host.")?
                .to_string()
        };
        if path.len() > 1024 {
            return Err("Match path too long.".into());
        }
        Ok(Self {
            host,
            wildcard,
            path: format!("/{path}"),
        })
    }
    fn matches(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or("");
        if url.scheme() != "https"
            || !(self.host.is_empty()
                || host == self.host
                || self.wildcard
                    && host
                        .strip_suffix(&self.host)
                        .is_some_and(|p| p.ends_with('.')))
        {
            return false;
        }
        let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
        let parts: Vec<_> = self.path.split('*').collect();
        if parts.len() == 1 {
            return path == self.path;
        }
        let Some(rest) = path
            .strip_prefix(parts[0])
            .and_then(|s| s.strip_suffix(parts.last().unwrap()))
        else {
            return false;
        };
        let mut tail = rest;
        for p in &parts[1..parts.len() - 1] {
            let Some(i) = tail.find(p) else { return false };
            tail = &tail[i + p.len()..]
        }
        true
    }
}
#[derive(Clone)]
pub struct Content {
    include: Vec<Pattern>,
    exclude: Vec<Pattern>,
    pub js: Vec<String>,
    pub css: Vec<String>,
}
impl Content {
    pub fn matches(&self, url: &Url) -> bool {
        let h = url.host_str().unwrap_or("");
        if [
            "accounts.firefox.com",
            "accounts-static.cdn.mozilla.net",
            "addons.mozilla.org",
            "discovery.addons.mozilla.org",
            "support.mozilla.org",
            "sync.services.mozilla.com",
            "install.mozilla.org",
            "oauth.accounts.firefox.com",
            "profile.accounts.firefox.com",
            "accounts.firefox.com.cn",
            "addons.mozilla.org.cn",
        ]
        .iter()
        .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        {
            return false;
        }
        self.include.iter().any(|p| p.matches(url)) && !self.exclude.iter().any(|p| p.matches(url))
    }
    pub fn read(zip: &mut ZipArchive<File>, v: &Value, total: &mut usize) -> Result<Self, String> {
        let obj = v.as_object().ok_or("Invalid content script.")?;
        for key in obj.keys() {
            if !matches!(
                key.as_str(),
                "matches" | "exclude_matches" | "css" | "js" | "run_at" | "all_frames"
            ) {
                return Err(format!("Unsupported content script option: {key}"));
            }
        }
        if obj
            .get("run_at")
            .is_some_and(|r| r != "document_idle" && r != "document_end")
        {
            return Err("Only document_end and document_idle are supported.".into());
        }
        let patterns = |key: &str| -> Result<Vec<Pattern>, String> {
            let Some(v) = obj.get(key) else {
                return Ok(vec![]);
            };
            let arr = v
                .as_array()
                .filter(|a| a.len() <= 64)
                .ok_or("Invalid match patterns.")?;
            arr.iter()
                .map(|p| Pattern::parse(p.as_str().ok_or("Invalid match pattern.")?))
                .collect()
        };
        let include = patterns("matches")?;
        let exclude = patterns("exclude_matches")?;
        if include.is_empty() {
            return Err("Content scripts require match patterns.".into());
        }
        let mut files = |key: &str| -> Result<Vec<String>, String> {
            let Some(v) = obj.get(key) else {
                return Ok(vec![]);
            };
            let mut out = vec![];
            for p in v
                .as_array()
                .filter(|a| a.len() <= 16)
                .ok_or("Too many content files.")?
            {
                let path = p.as_str().ok_or("Invalid content file.")?;
                if path.starts_with('/')
                    || path.contains('\\')
                    || path.split('/').any(|c| c == ".." || c.is_empty())
                {
                    return Err("Invalid package path.".into());
                }
                let mut text = String::new();
                zip.by_name(path)
                    .map_err(|e| e.to_string())?
                    .take(65537)
                    .read_to_string(&mut text)
                    .map_err(|e| e.to_string())?;
                *total += text.len();
                if text.len() > 65536 || *total > 262144 {
                    return Err("Content files exceed the limit.".into());
                }
                out.push(text);
            }
            Ok(out)
        };
        let js = files("js")?;
        let css = files("css")?;
        if js.is_empty() && css.is_empty() {
            return Err("No content scripts or styles found.".into());
        }
        Ok(Self {
            include,
            exclude,
            js,
            css,
        })
    }
}
