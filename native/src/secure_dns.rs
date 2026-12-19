use std::{
    collections::HashMap,
    fs, io,
    net::{IpAddr, SocketAddr},
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};
use ureq::{
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
        transport::{DefaultConnector, NextTimeout},
    },
    Agent, Error,
};

pub const DEFAULT_PROVIDER: usize = 3;

static PROVIDER: AtomicUsize = AtomicUsize::new(DEFAULT_PROVIDER);

const DNS_CACHE_TTL: Duration = Duration::from_secs(300);
const DNS_CACHE_MAX_ENTRIES: usize = 512;

fn dns_cache() -> &'static Mutex<HashMap<(usize, String), (Instant, Vec<IpAddr>)>> {
    static CACHE: OnceLock<Mutex<HashMap<(usize, String), (Instant, Vec<IpAddr>)>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn current_provider() -> usize {
    PROVIDER.load(Ordering::Relaxed)
}

pub fn select(provider: usize) {
    let prev = PROVIDER.swap(provider, Ordering::Relaxed);
    if prev != provider {
        if let Ok(mut cache) = dns_cache().lock() {
            cache.clear();
        }
    }
}

pub fn webview_config(provider: usize) -> (&'static str, &'static str) {
    match provider {
        1 => ("automatic", "https://cloudflare-dns.com/dns-query{?dns}"),
        2 => ("automatic", "https://dns.google/dns-query{?dns}"),
        3 => ("automatic", "https://unfiltered.adguard-dns.com/dns-query{?dns}"),
        4 => ("automatic", "https://dns.quad9.net/dns-query{?dns}"),
        5 => ("automatic", "https://doh.opendns.com/dns-query{?dns}"),
        _ => ("off", ""),
    }
}

pub fn sync_webview_local_state(profile_dir: &Path, provider: usize) -> io::Result<()> {
    let eb_dir = profile_dir.join("EBWebView");
    let path = eb_dir.join("Local State");
    let (mode, templates) = webview_config(provider);
    let mut root = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)
            .unwrap_or_else(|_| serde_json::json!({})),
        Err(err) if err.kind() == io::ErrorKind::NotFound => serde_json::json!({}),
        Err(err) => return Err(err),
    };
    if !root.is_object() {
        root = serde_json::json!({});
    }
    let desired = serde_json::json!({
        "mode": mode,
        "templates": templates,
    });
    if root.get("dns_over_https") == Some(&desired) && path.exists() {
        return Ok(());
    }
    if let Some(obj) = root.as_object_mut() {
        obj.insert("dns_over_https".into(), desired);
    }
    fs::create_dir_all(&eb_dir)?;
    let bytes = serde_json::to_vec(&root).map_err(io::Error::other)?;
    let temp = eb_dir.join(format!("Local State.{}.tmp", std::process::id()));
    fs::write(&temp, &bytes)?;
    if fs::rename(&temp, &path).is_err() {
        let _ = fs::remove_file(&temp);
        fs::write(&path, &bytes)?;
    }
    Ok(())
}

pub fn agent(config: Config) -> Agent {
    match PROVIDER.load(Ordering::Relaxed) {
        1 => Agent::with_parts(config, DefaultConnector::default(), Doh::Cloudflare),
        2 => Agent::with_parts(config, DefaultConnector::default(), Doh::Google),
        3 => Agent::with_parts(config, DefaultConnector::default(), Doh::AdGuard),
        _ => Agent::new_with_config(config),
    }
}

pub fn resolve(
    uri: &Uri,
    config: &Config,
    timeout: NextTimeout,
) -> Result<ResolvedSocketAddrs, Error> {
    match PROVIDER.load(Ordering::Relaxed) {
        1 => Doh::Cloudflare.resolve(uri, config, timeout),
        2 => Doh::Google.resolve(uri, config, timeout),
        3 => Doh::AdGuard.resolve(uri, config, timeout),
        _ => DefaultResolver::default().resolve(uri, config, timeout),
    }
}

#[derive(Debug)]
enum Doh {
    Cloudflare,
    Google,
    AdGuard,
}

#[derive(Debug)]
struct Bootstrap(IpAddr);
impl Resolver for Bootstrap {
    fn resolve(&self, _: &Uri, _: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, Error> {
        let mut result = self.empty();
        result.push(SocketAddr::new(self.0, 443));
        Ok(result)
    }
}

fn answers(body: &str, kind: u16) -> Vec<IpAddr> {
    let Ok(response) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    if response["Status"].as_u64() != Some(0) {
        return Vec::new();
    }
    response["Answer"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|record| record["type"].as_u64() == Some(u64::from(kind)))
        .filter_map(|record| record["data"].as_str()?.parse::<IpAddr>().ok())
        .filter(|ip| ip.is_ipv4() == (kind == 1))
        .take(16)
        .collect()
}

fn doh_client(bootstrap: [u8; 4]) -> &'static Agent {
    static CLOUDFLARE: OnceLock<Agent> = OnceLock::new();
    static GOOGLE: OnceLock<Agent> = OnceLock::new();
    static ADGUARD: OnceLock<Agent> = OnceLock::new();
    let slot = match bootstrap {
        [1, 1, 1, 1] => &CLOUDFLARE,
        [8, 8, 8, 8] => &GOOGLE,
        _ => &ADGUARD,
    };
    slot.get_or_init(|| {
        let config = Agent::config_builder()
            .https_only(true)
            .proxy(None)
            .timeout_global(Some(Duration::from_secs(4)))
            .max_redirects(0)
            .max_redirects_will_error(true)
            .build();
        Agent::with_parts(
            config,
            DefaultConnector::default(),
            Bootstrap(bootstrap.into()),
        )
    })
}

impl Resolver for Doh {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, Error> {
        let host = uri.host().ok_or(Error::HostNotFound)?;
        let host = host.trim_end_matches('.');
        if host.parse::<IpAddr>().is_ok()
            || host.starts_with('[')
            || !host.contains('.')
            || [".localhost", ".local", ".lan", ".internal", ".home.arpa"]
                .iter()
                .any(|suffix| host.ends_with(suffix))
        {
            return DefaultResolver::default().resolve(uri, config, timeout);
        }
        let port = uri.port_u16().unwrap_or(443);
        let (provider_id, endpoint, bootstrap) = match self {
            Self::Cloudflare => (1usize, "https://cloudflare-dns.com/dns-query", [1, 1, 1, 1]),
            Self::Google => (2usize, "https://dns.google/resolve", [8, 8, 8, 8]),
            Self::AdGuard => (3usize, "https://unfiltered.adguard-dns.com/resolve", [94, 140, 14, 140]),
        };
        let cache_key = (provider_id, host.to_ascii_lowercase());
        if let Ok(cache) = dns_cache().lock() {
            if let Some((expires, ips)) = cache.get(&cache_key) {
                if Instant::now() < *expires {
                    let mut cached = self.empty();
                    for &ip in ips {
                        cached.push(SocketAddr::new(ip, port));
                    }
                    if !cached.is_empty() {
                        return Ok(cached);
                    }
                }
            }
        }
        let budget = (*timeout.after).min(Duration::from_secs(4));
        let start = Instant::now();
        let client = doh_client(bootstrap);
        let mut ips = Vec::new();
        for kind in [1u16, 28] {
            if budget.checked_sub(start.elapsed()).is_none() {
                break;
            }
            if let Ok(mut response) = client
                .get(endpoint)
                .query("name", host)
                .query("type", kind.to_string())
                .header("Accept", "application/dns-json")
                .call()
            {
                if let Ok(body) = response
                    .body_mut()
                    .with_config()
                    .limit(64 * 1024)
                    .read_to_string()
                {
                    ips.extend(answers(&body, kind));
                }
            }
            if !ips.is_empty() {
                break;
            }
        }
        if !ips.is_empty() {
            if let Ok(mut cache) = dns_cache().lock() {
                if cache.len() >= DNS_CACHE_MAX_ENTRIES {
                    let now = Instant::now();
                    cache.retain(|_, (expires, _)| *expires > now);
                    if cache.len() >= DNS_CACHE_MAX_ENTRIES {
                        cache.clear();
                    }
                }
                cache.insert(cache_key, (Instant::now() + DNS_CACHE_TTL, ips.clone()));
            }
            let mut result = self.empty();
            for ip in ips {
                result.push(SocketAddr::new(ip, port));
            }
            return Ok(result);
        }
        Err(Error::HostNotFound)
    }
}

#[test]
fn answers_ignore_cname_data_and_failed_queries() {
    assert_eq!(
        answers(
            r#"{"Status":0,"Answer":[{"type":5,"data":"other.example"},{"type":1,"data":"192.0.2.1"}]}"#,
            1
        ),
        vec!["192.0.2.1".parse::<IpAddr>().unwrap()]
    );
    assert!(answers(
        r#"{"Status":3,"Answer":[{"type":1,"data":"192.0.2.1"}]}"#,
        1
    )
    .is_empty());
}

#[test]
fn webview_local_state_syncs_secure_dns_and_preserves_other_keys() {
    let dir = tempfile::tempdir().unwrap();
    let eb = dir.path().join("EBWebView");
    fs::create_dir_all(&eb).unwrap();
    let state_path = eb.join("Local State");
    fs::write(&state_path, r#"{"profile":{"name":"Default"}}"#).unwrap();

    sync_webview_local_state(dir.path(), 1).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert_eq!(saved["profile"]["name"], "Default");
    assert_eq!(saved["dns_over_https"]["mode"], "automatic");
    assert_eq!(
        saved["dns_over_https"]["templates"],
        "https://cloudflare-dns.com/dns-query{?dns}"
    );

    sync_webview_local_state(dir.path(), 3).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert_eq!(saved["dns_over_https"]["mode"], "automatic");
    assert_eq!(
        saved["dns_over_https"]["templates"],
        "https://unfiltered.adguard-dns.com/dns-query{?dns}"
    );

    sync_webview_local_state(dir.path(), 0).unwrap();
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_path).unwrap()).unwrap();
    assert_eq!(saved["dns_over_https"]["mode"], "off");
    assert_eq!(saved["dns_over_https"]["templates"], "");
}

#[test]
#[ignore = "contacts the public Cloudflare DNS resolver and example.com"]
fn native_https_works_with_secure_dns() {
    select(1);
    let config = Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(10)))
        .build();
    let response = agent(config).get("https://example.com/").call();
    select(DEFAULT_PROVIDER);
    assert!(response.unwrap().status().is_success());
}
