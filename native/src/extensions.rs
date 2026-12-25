use crate::destination;
use serde_json::Value;
use std::{
    collections::HashSet,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
};
use url::Url;
use zip::ZipArchive;

#[derive(Default, Clone)]
pub struct Addons {
    filter_pack: Option<PathBuf>,
    providers: Vec<(String, String)>,
    domains: Arc<HashSet<String>>,
    hosts: Arc<HashSet<String>>,
}

impl Addons {
    /// Loads the lightweight Peter Lowe host blocklist from the bundled uBlock archive
    /// (without the heavy duplicate regex filter engine; full uBlock Origin handles full rules).
    pub fn load_filter_pack(&mut self, directory: &Path) -> Result<(), String> {
        let mut staged = self.clone();
        staged.filter_pack = Some(directory.to_path_buf());
        staged.install_package(&directory.join("ublock-origin.xpi"), true)?;
        *self = staged;
        Ok(())
    }

    pub fn network_blocked(&self, url: &Url, _source: &Url, _kind: &str) -> bool {
        self.host_blocked(url) || self.domain_blocked(url)
    }

    pub fn blocked(&self, url: &Url) -> bool {
        self.host_blocked(url) || self.domain_blocked(url)
    }

    fn domain_blocked(&self, url: &Url) -> bool {
        if self.domains.is_empty() {
            return false;
        }
        let mut host = url.host_str().unwrap_or("").trim_end_matches('.');
        loop {
            if self.domains.contains(host) {
                return true;
            }
            let Some((_, parent)) = host.split_once('.') else {
                return false;
            };
            host = parent;
        }
    }

    pub fn host_blocked(&self, url: &Url) -> bool {
        let mut host = url.host_str().unwrap_or("").trim_end_matches('.');
        loop {
            if self.hosts.contains(host) {
                return true;
            }
            let Some((_, parent)) = host.split_once('.') else {
                return false;
            };
            host = parent;
        }
    }

    pub fn address(&self, input: &str) -> Result<Url, String> {
        if let Some((key, terms)) = input.trim().split_once(' ') {
            let (_, template) = self
                .providers
                .iter()
                .find(|(k, _)| k == key)
                .ok_or("Enter an HTTPS address or an installed search keyword.")?;
            let query: String =
                url::form_urlencoded::byte_serialize(terms.trim().as_bytes()).collect();
            return destination(&template.replace("{searchTerms}", &query), None)
                .map_err(str::to_owned);
        }
        crate::web_destination(input, None).map_err(str::to_owned)
    }

    pub fn install(&mut self, path: &Path) -> Result<String, String> {
        self.install_package(path, false)
    }

    fn install_package(&mut self, path: &Path, require_ublock: bool) -> Result<String, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        if file.metadata().map_err(|e| e.to_string())?.len() > 64 * 1024 * 1024 {
            return Err("Extension exceeds the package size limit.".into());
        }
        let mut zip = ZipArchive::new(file).map_err(|e| e.to_string())?;
        let manifest = json_entry(&mut zip, "manifest.json")?;
        if manifest
            .pointer("/browser_specific_settings/gecko/id")
            .or_else(|| manifest.pointer("/applications/gecko/id"))
            .and_then(Value::as_str)
            == Some("uBlock0@raymondhill.net")
        {
            let entry = zip
                .by_name("assets/thirdparties/pgl.yoyo.org/as/serverlist")
                .map_err(|_| "This uBlock package has no bundled Peter Lowe host list.")?;
            let mut list = String::new();
            entry
                .take(524289)
                .read_to_string(&mut list)
                .map_err(|e| e.to_string())?;
            if list.len() > 524288 {
                return Err("Host list exceeds the size limit.".into());
            }
            let mut domains = HashSet::new();
            for line in list.lines() {
                let mut parts = line.split('#').next().unwrap_or("").split_whitespace();
                if !matches!(parts.next(), Some("127.0.0.1" | "0.0.0.0")) {
                    continue;
                }
                for host in parts {
                    if let Ok(url::Host::Domain(d)) = url::Host::parse(host) {
                        domains.insert(d);
                    }
                }
            }
            if domains.len() > 20000 {
                return Err("Too many domain rules.".into());
            }
            self.hosts = Arc::new(domains);
            return Ok("Loaded the lightweight Peter Lowe host blocklist.".into());
        }
        if require_ublock {
            return Err("The filter pack requires a uBlock Origin Firefox XPI.".into());
        }
        let obj = manifest.as_object().ok_or("Invalid manifest.")?;
        if !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)) {
            return Err("Unsupported manifest version.".into());
        }
        let mut staged = self.clone();
        let mut labels = Vec::new();
        if let Some(settings) = obj.get("chrome_settings_overrides") {
            if settings.as_object().is_none_or(|s| s.len() != 1) {
                return Err("Unsupported settings override.".into());
            }
            let s = &settings["search_provider"];
            let keyword = s["keyword"]
                .as_str()
                .filter(|k| !k.is_empty() && !k.chars().any(char::is_whitespace))
                .ok_or("Search keyword required.")?;
            let template = s["search_url"].as_str().ok_or("Search URL required.")?;
            if s.get("search_url_post_params").is_some()
                || !template.contains("{searchTerms}")
                || !template.starts_with("https://")
            {
                return Err("Only HTTPS GET search providers are supported.".into());
            }
            let probe = destination(&template.replace("{searchTerms}", "probe"), None)?;
            if template.split('/').nth(2).unwrap_or("").contains('{') || probe.host_str().is_none()
            {
                return Err("Search destination must have a fixed host.".into());
            }
            staged.providers.retain(|(k, _)| k != keyword);
            staged.providers.push((keyword.into(), template.into()));
            labels.push(format!("Use {keyword} followed by a search term."));
        }
        if let Some(dnr) = obj.get("declarative_net_request") {
            let resources = dnr["rule_resources"]
                .as_array()
                .ok_or("Missing rule resources.")?;
            if resources.len() > 16 {
                return Err("Too many rulesets.".into());
            }
            for resource in resources.iter().filter(|r| r["enabled"] == true) {
                let rules = json_entry(
                    &mut zip,
                    resource["path"].as_str().ok_or("Missing ruleset path.")?,
                )?;
                for rule in rules.as_array().ok_or("Invalid ruleset.")? {
                    let condition = rule["condition"]
                        .as_object()
                        .ok_or("Invalid rule condition.")?;
                    if rule["action"]["type"] != "block"
                        || condition
                            .keys()
                            .any(|k| !matches!(k.as_str(), "requestDomains" | "resourceTypes"))
                    {
                        return Err("Only domain-based blocking rules are supported.".into());
                    }
                    if let Some(types) = condition.get("resourceTypes") {
                        if !types
                            .as_array()
                            .ok_or("Invalid resource types.")?
                            .iter()
                            .any(|v| v == "main_frame")
                        {
                            continue;
                        }
                    }
                    let domains = Arc::make_mut(&mut staged.domains);
                    for domain in rule["condition"]["requestDomains"]
                        .as_array()
                        .ok_or("Missing requestDomains.")?
                    {
                        let d = domain.as_str().ok_or("Invalid domain.")?;
                        let parsed = url::Host::parse(d).map_err(|_| "Invalid domain.")?;
                        domains.insert(parsed.to_string().trim_end_matches('.').to_owned());
                        if domains.len() > 20000 {
                            return Err("Too many domain rules.".into());
                        }
                    }
                }
            }
            labels.push("Domain blocking enabled.".to_owned());
        }
        if labels.is_empty() {
            return Err("No supported extension features found.".into());
        }
        *self = staged;
        Ok(format!(
            "{}  {}",
            manifest["name"].as_str().unwrap_or("Extension"),
            labels.join(" ")
        ))
    }
}

fn json_entry(zip: &mut ZipArchive<File>, name: &str) -> Result<Value, String> {
    let entry = zip.by_name(name).map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    entry
        .take(524289)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() > 524288 {
        return Err("Extension resource exceeds 512 KiB.".into());
    }
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}
