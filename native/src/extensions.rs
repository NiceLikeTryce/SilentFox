use crate::destination;
use serde_json::Value;
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use url::Url;
use zip::ZipArchive;

const COMMUNITY_LISTS: [&str; 4] = ["privacy.txt", "badware.txt", "unbreak.txt", "cookies.txt"];
const FILTER_CACHE_MAGIC: &[u8; 8] = b"SFXC0001";

fn filter_pack_fingerprint(directory: &Path) -> Option<String> {
    use std::time::UNIX_EPOCH;
    let mut out = String::new();
    for name in std::iter::once("ublock-origin.xpi").chain(COMMUNITY_LISTS) {
        let meta = std::fs::metadata(directory.join(name)).ok()?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        out.push_str(name);
        out.push(':');
        out.push_str(&meta.len().to_string());
        out.push(':');
        out.push_str(&modified.to_string());
        out.push(';');
    }
    Some(out)
}

fn load_cached_filters(
    directory: &Path,
    fingerprint: &str,
) -> Option<(adblock::Engine, std::collections::HashSet<String>)> {
    let data = std::fs::read(directory.join(".engine-cache.bin")).ok()?;
    if data.len() < 16 || &data[..8] != FILTER_CACHE_MAGIC {
        return None;
    }
    let mut cursor = 8usize;
    let read_u32 = |c: &mut usize| -> Option<usize> {
        let slice = data.get(*c..*c + 4)?;
        *c += 4;
        Some(u32::from_le_bytes(slice.try_into().ok()?) as usize)
    };
    let fp_len = read_u32(&mut cursor)?;
    let fp_bytes = data.get(cursor..cursor + fp_len)?;
    cursor += fp_len;
    if fp_bytes != fingerprint.as_bytes() {
        return None;
    }
    let hosts_len = read_u32(&mut cursor)?;
    let hosts_bytes = data.get(cursor..cursor + hosts_len)?;
    cursor += hosts_len;
    let engine_len = read_u32(&mut cursor)?;
    let engine_bytes = data.get(cursor..cursor + engine_len)?;
    if cursor + engine_len != data.len() {
        return None;
    }
    let hosts_text = std::str::from_utf8(hosts_bytes).ok()?;
    let hosts: std::collections::HashSet<String> = hosts_text
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect();
    let mut engine = adblock::Engine::default();
    engine.deserialize(engine_bytes).ok()?;
    Some((engine, hosts))
}

fn save_cached_filters(
    directory: &Path,
    fingerprint: &str,
    engine: &adblock::Engine,
    hosts: &std::collections::HashSet<String>,
) {
    let engine_bytes = engine.serialize();
    let mut hosts_text = String::with_capacity(hosts.len() * 20);
    for host in hosts {
        hosts_text.push_str(host);
        hosts_text.push('\n');
    }
    let mut out =
        Vec::with_capacity(20 + fingerprint.len() + hosts_text.len() + engine_bytes.len());
    out.extend_from_slice(FILTER_CACHE_MAGIC);
    out.extend_from_slice(&(fingerprint.len() as u32).to_le_bytes());
    out.extend_from_slice(fingerprint.as_bytes());
    out.extend_from_slice(&(hosts_text.len() as u32).to_le_bytes());
    out.extend_from_slice(hosts_text.as_bytes());
    out.extend_from_slice(&(engine_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&engine_bytes);
    let tmp = directory.join(format!(".engine-cache-{}.tmp", std::process::id()));
    if std::fs::write(&tmp, &out).is_ok() {
        let target = directory.join(".engine-cache.bin");
        if std::fs::rename(&tmp, &target).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

#[derive(Default, Clone)]
pub struct Addons {
    content: Vec<std::sync::Arc<crate::content_scripts::Content>>,
    filters: Option<std::sync::Arc<adblock::Engine>>,
    filter_pack: Option<PathBuf>,
    providers: Vec<(String, String)>,
    domains: Vec<String>,
    hosts: std::sync::Arc<std::collections::HashSet<String>>,
}
impl Addons {
    pub(crate) fn content_for<'a>(
        &'a self,
        url: &'a Url,
    ) -> impl Iterator<Item = &'a crate::content_scripts::Content> {
        self.content
            .iter()
            .map(AsRef::as_ref)
            .filter(move |c| c.matches(url))
    }
    pub fn load_filter_pack(&mut self, directory: &Path) -> Result<(), String> {
        let fingerprint = filter_pack_fingerprint(directory);
        if let Some(fp) = &fingerprint {
            if let Some((engine, hosts)) = load_cached_filters(directory, fp) {
                self.filter_pack = Some(directory.to_path_buf());
                self.filters = Some(std::sync::Arc::new(engine));
                self.hosts = std::sync::Arc::new(hosts);
                return Ok(());
            }
        }
        let mut staged = self.clone();
        staged.filter_pack = Some(directory.to_path_buf());
        staged.install_package(&directory.join("ublock-origin.xpi"), true)?;
        if let (Some(fp), Some(engine)) = (fingerprint.as_deref(), staged.filters.as_deref()) {
            save_cached_filters(directory, fp, engine, &staged.hosts);
        }
        *self = staged;
        Ok(())
    }

    pub fn network_blocked(&self, url: &Url, source: &Url, kind: &str) -> bool {
        self.filters.as_ref().is_some_and(|engine| {
            adblock::request::Request::new(url.as_str(), source.as_str(), kind, "GET")
                .is_ok_and(|req| engine.check_network_request(&req).should_block())
        })
    }
    pub fn hidden_nodes(
        &self,
        url: &Url,
        dom: &scraper::Html,
    ) -> std::collections::HashSet<ego_tree::NodeId> {
        let mut hidden = std::collections::HashSet::new();
        let Some(engine) = self.filters.as_ref() else {
            return hidden;
        };
        let resources = engine.url_cosmetic_resources(url.as_str());
        let mut selectors = resources.hide_selectors.into_iter().collect::<Vec<_>>();
        if !resources.generichide {
            static CLASS_ID_SEL: std::sync::OnceLock<scraper::Selector> =
                std::sync::OnceLock::new();
            let sel =
                CLASS_ID_SEL.get_or_init(|| scraper::Selector::parse("[class], [id]").unwrap());
            let mut ids = std::collections::BTreeSet::new();
            let mut classes = std::collections::BTreeSet::new();
            for el in dom.select(sel).take(4096) {
                ids.extend(el.value().id());
                classes.extend(el.value().classes().take(32));
            }
            selectors.extend(engine.hidden_class_id_selectors(classes, ids, &resources.exceptions));
        }
        selectors.sort_unstable();
        selectors.dedup();
        for s in selectors.into_iter().filter(|s| s.len() <= 256).take(256) {
            if let Ok(selector) = scraper::Selector::parse(&s) {
                hidden.extend(dom.select(&selector).map(|el| el.id()));
            }
        }
        hidden
    }
    pub fn blocked(&self, url: &Url) -> bool {
        let host = url.host_str().unwrap_or("").trim_end_matches('.');
        self.network_blocked(url, url, "document")
            || self.host_blocked(url)
            || self.domains.iter().any(|d| {
                host == d
                    || host
                        .strip_suffix(d)
                        .is_some_and(|prefix| prefix.ends_with('.'))
            })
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
        if file.metadata().map_err(|e| e.to_string())?.len() > 16 * 1024 * 1024 {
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
            let mut domains = Vec::new();
            for line in list.lines() {
                let mut parts = line.split('#').next().unwrap_or("").split_whitespace();
                if !matches!(parts.next(), Some("127.0.0.1" | "0.0.0.0")) {
                    continue;
                }
                for host in parts {
                    if let Ok(url::Host::Domain(d)) = url::Host::parse(host) {
                        domains.push(d)
                    }
                }
            }
            domains.sort_unstable();
            domains.dedup();
            if domains.len() > 20000 {
                return Err("Too many domain rules.".into());
            }
            let mut filters = adblock::lists::FilterSet::new(false);
            for path in [
                "assets/thirdparties/easylist/easylist.txt",
                "assets/thirdparties/easylist/easyprivacy.txt",
            ] {
                let entry = zip.by_name(path).map_err(|_| format!("Missing {path}"))?;
                filters.add_filter_list(read_filter_list(entry)?, Default::default());
            }
            if let Some(directory) = &self.filter_pack {
                for name in COMMUNITY_LISTS {
                    let file = File::open(directory.join(name))
                        .map_err(|error| format!("{name}: {error}"))?;
                    let rules =
                        read_filter_list(file).map_err(|error| format!("{name}: {error}"))?;
                    let supported = unconditional_rules(&rules).collect::<Vec<_>>().join("\n");
                    filters.add_filter_list(supported, Default::default());
                }
            }
            self.filters = Some(std::sync::Arc::new(adblock::Engine::new_with_filter_set(
                filters,
            )));
            self.hosts = std::sync::Arc::new(domains.into_iter().collect());
            let mut message = "Imported EasyList, EasyPrivacy and the Peter Lowe host list into SilentFox’s native filter engine.".to_owned();
            if self.filter_pack.is_some() {
                message.push_str(
                    " Privacy, Badware risks, Unbreak and Cookie Notices are also active.",
                );
            }
            return Ok(message);
        }
        if require_ublock {
            return Err("The filter pack requires a uBlock Origin Firefox XPI.".into());
        }
        let obj = manifest.as_object().ok_or("Invalid manifest.")?;
        for key in obj.keys() {
            if !matches!(
                key.as_str(),
                "name"
                    | "manifest_version"
                    | "version"
                    | "description"
                    | "author"
                    | "homepage_url"
                    | "icons"
                    | "browser_specific_settings"
                    | "applications"
                    | "permissions"
                    | "chrome_settings_overrides"
                    | "declarative_net_request"
                    | "short_name"
                    | "content_scripts"
            ) {
                return Err(format!("Unsupported Firefox extension feature: {key}"));
            }
        }
        if !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3)) {
            return Err("Unsupported manifest version.".into());
        }
        let mut staged = self.clone();
        let mut labels = Vec::new();
        if let Some(v) = obj.get("content_scripts") {
            let entries = v
                .as_array()
                .filter(|a| !a.is_empty() && a.len() <= 8)
                .ok_or("Invalid content_scripts.")?;
            let mut total = 0;
            for e in entries {
                staged
                    .content
                    .push(std::sync::Arc::new(crate::content_scripts::Content::read(
                        &mut zip, e, &mut total,
                    )?));
            }
            labels.push("Scoped content scripts and styles (SilentFox DOM subset).".into());
        }
        if let Some(perms) = obj.get("permissions") {
            if perms
                .as_array()
                .ok_or("Invalid permissions.")?
                .iter()
                .any(|v| v.as_str() != Some("declarativeNetRequest"))
            {
                return Err("Unsupported extension permissions.".into());
            }
        }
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
            if !manifest["permissions"]
                .as_array()
                .is_some_and(|p| p.iter().any(|v| v == "declarativeNetRequest"))
            {
                return Err("Missing declarativeNetRequest permission.".into());
            }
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
                    for domain in rule["condition"]["requestDomains"]
                        .as_array()
                        .ok_or("Missing requestDomains.")?
                    {
                        let d = domain.as_str().ok_or("Invalid domain.")?;
                        let parsed = url::Host::parse(d).map_err(|_| "Invalid domain.")?;
                        staged
                            .domains
                            .push(parsed.to_string().trim_end_matches('.').to_owned());
                        if staged.domains.len() > 20000 {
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

fn read_filter_list(source: impl Read) -> Result<String, String> {
    const LIMIT: usize = 4 * 1024 * 1024;
    let mut rules = String::new();
    source
        .take((LIMIT + 1) as u64)
        .read_to_string(&mut rules)
        .map_err(|e| e.to_string())?;
    if rules.len() > LIMIT {
        return Err("Filter list exceeds 4 MiB.".into());
    }
    Ok(rules)
}

fn unconditional_rules(rules: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0_usize;
    rules.lines().map(str::trim).filter(move |line| {
        if line.starts_with("!#if ") {
            depth += 1;
            return false;
        }
        if *line == "!#endif" {
            depth = depth.saturating_sub(1);
            return false;
        }
        depth == 0 && !line.is_empty() && !line.starts_with('!')
    })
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
