use std::{
    net::{IpAddr, SocketAddr},
    sync::atomic::{AtomicUsize, Ordering},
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

static PROVIDER: AtomicUsize = AtomicUsize::new(0);

pub fn select(provider: usize) {
    PROVIDER.store(provider, Ordering::Relaxed);
}

pub fn agent(config: Config) -> Agent {
    match PROVIDER.load(Ordering::Relaxed) {
        1 => Agent::with_parts(config, DefaultConnector::default(), Doh::Cloudflare),
        2 => Agent::with_parts(config, DefaultConnector::default(), Doh::Google),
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
        _ => DefaultResolver::default().resolve(uri, config, timeout),
    }
}

#[derive(Debug)]
enum Doh {
    Cloudflare,
    Google,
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
        let (endpoint, bootstrap) = match self {
            Self::Cloudflare => ("https://cloudflare-dns.com/dns-query", [1, 1, 1, 1]),
            Self::Google => ("https://dns.google/resolve", [8, 8, 8, 8]),
        };
        let budget = (*timeout.after).min(Duration::from_secs(4));
        let start = Instant::now();
        let mut result = self.empty();
        for kind in [1u16, 28] {
            let Some(time) = budget.checked_sub(start.elapsed()) else {
                break;
            };
            let config = Agent::config_builder()
                .https_only(true)
                .proxy(None)
                .timeout_global(Some(time))
                .max_redirects(0)
                .max_redirects_will_error(true)
                .build();
            let client = Agent::with_parts(
                config,
                DefaultConnector::default(),
                Bootstrap(bootstrap.into()),
            );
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
                    for ip in answers(&body, kind) {
                        result.push(SocketAddr::new(ip, uri.port_u16().unwrap_or(443)));
                    }
                }
            }
            if !result.is_empty() {
                return Ok(result);
            }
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
#[ignore = "contacts the public Cloudflare DNS resolver and example.com"]
fn native_https_works_with_secure_dns() {
    select(1);
    let config = Agent::config_builder()
        .https_only(true)
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(10)))
        .build();
    let response = agent(config).get("https://example.com/").call();
    select(0);
    assert!(response.unwrap().status().is_success());
}
