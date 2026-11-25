use serde::{Deserialize, Serialize};
use std::{fs, io, io::Write, path::Path, sync::OnceLock, time::Duration};
use url::{Host, Url};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub endpoint: Option<String>,
    pub enabled: bool,
}

struct Active {
    endpoint: String,
    proxy: ureq::Proxy,
}

static ACTIVE: OnceLock<Option<Active>> = OnceLock::new();

pub fn endpoint(input: &str) -> Result<String, &'static str> {
    let input = input.trim();
    let parsed = if input.contains("://") {
        Url::parse(input)
    } else {
        Url::parse(&format!("http://{input}"))
    };
    let url = parsed.map_err(|_| "Enter an HTTP or HTTPS proxy address.")?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.path() != "/"
        || url.port() == Some(0)
        || !url.host().is_some_and(|host| match host {
            Host::Domain(name) => name
                .bytes()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == b'.' || ch == b'-'),
            _ => true,
        })
        || input.chars().any(|ch| ch.is_whitespace() || ch == '\\')
    {
        return Err("Use an HTTP or HTTPS proxy hostname and port, without credentials or a path.");
    }
    Ok(url.origin().ascii_serialization())
}

impl Config {
    pub fn load(directory: &Path) -> io::Result<Self> {
        let path = directory.join("silentfox-proxy.json");
        let mut config = match fs::read(path) {
            Ok(raw) => serde_json::from_slice::<Self>(&raw)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self {
                endpoint: std::env::var("SILENTFOX_PROXY_URL")
                    .ok()
                    .filter(|value| !value.trim().is_empty()),
                enabled: false,
            },
            Err(error) => return Err(error),
        };
        config.endpoint = config
            .endpoint
            .as_deref()
            .map(endpoint)
            .transpose()
            .map_err(io::Error::other)?;
        if config.enabled && config.endpoint.is_none() {
            return Err(io::Error::other(
                "The enabled proxy is missing its address.",
            ));
        }
        Ok(config)
    }

    pub fn save(&self, directory: &Path) -> io::Result<()> {
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, self)?;
        file.flush()?;
        file.persist(directory.join("silentfox-proxy.json"))
            .map_err(|error| error.error)?;
        Ok(())
    }

    pub fn check_enable(&self) -> io::Result<()> {
        if !self.enabled {
            return Ok(());
        }
        if self.endpoint.is_none() {
            return Err(io::Error::other("Configure a proxy address first."));
        }
        if std::env::var_os("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS")
            .is_some_and(|value| !value.is_empty())
        {
            return Err(io::Error::other(
                "Clear the WebView2 browser-argument override before enabling the SilentFox proxy.",
            ));
        }
        Ok(())
    }
}

pub fn initialize(config: &Config) -> io::Result<()> {
    config.check_enable()?;
    let active = if config.enabled {
        let endpoint =
            endpoint(config.endpoint.as_deref().unwrap_or("")).map_err(io::Error::other)?;
        let proxy = ureq::Proxy::new(&endpoint).map_err(io::Error::other)?;
        Some(Active { endpoint, proxy })
    } else {
        None
    };
    ACTIVE
        .set(active)
        .map_err(|_| io::Error::other("The browser proxy is already initialized."))
}

pub fn enabled() -> bool {
    ACTIVE.get().is_some_and(Option::is_some)
}

pub fn webview_arguments() -> Option<String> {
    ACTIVE.get().and_then(Option::as_ref).map(|active| format!(
        "--proxy-server={} --proxy-bypass-list=\"<-loopback>\" --disable-quic --force-webrtc-ip-handling-policy=disable_non_proxied_udp",
        active.endpoint,
    ))
}

pub fn https_client(seconds: u64, redirect_error: bool) -> ureq::Agent {
    let mut builder = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(redirect_error)
        .timeout_global(Some(Duration::from_secs(seconds)));
    if let Some(active) = ACTIVE.get().and_then(Option::as_ref) {
        builder = builder.proxy(Some(active.proxy.clone()));
    }
    builder.build().into()
}

#[test]
fn accepts_proxy_addresses_without_paths_or_credentials() {
    assert_eq!(
        endpoint("localhost:8080"),
        Ok("http://localhost:8080".into())
    );
    assert_eq!(
        endpoint("https://[::1]:8443"),
        Ok("https://[::1]:8443".into())
    );
    for invalid in [
        "",
        "http://user:pass@host:80",
        "http://host/path",
        "socks5://host:1080",
        "http://host,other",
        "http://host\n--no-proxy-server",
    ] {
        assert!(endpoint(invalid).is_err(), "{invalid}");
    }
}
