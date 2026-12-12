use serde::{Deserialize, Serialize};
use std::{fs, io, io::Write, path::Path, sync::OnceLock, time::Duration};
use url::{Host, Url};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    endpoint: Option<String>,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    toolbar_available: Option<bool>,
    #[serde(skip)]
    default_endpoint: Option<String>,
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
        let runtime_endpoint = std::env::var("SILENTFOX_PROXY_URL").ok();
        Self::load_with_defaults(
            directory,
            option_env!("SILENTFOX_RELEASE_PROXY_URL"),
            runtime_endpoint.as_deref(),
        )
    }

    fn load_with_defaults(
        directory: &Path,
        release_endpoint: Option<&str>,
        runtime_endpoint: Option<&str>,
    ) -> io::Result<Self> {
        let path = directory.join("silentfox-proxy.json");
        let mut config = match fs::read(path) {
            Ok(raw) => serde_json::from_slice::<Self>(&raw)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => return Err(error),
        };
        if !config.toolbar_available() {
            config.enabled = false;
            return Ok(config);
        }
        match (config.endpoint.as_deref(), release_endpoint) {
            (Some(address), _) => {
                config.endpoint = Some(endpoint(address).map_err(io::Error::other)?)
            }
            (None, Some(address)) => {
                let address = endpoint(address).map_err(io::Error::other)?;
                if !address.starts_with("https://") {
                    return Err(io::Error::other("A preloaded proxy must use HTTPS."));
                }
                config.default_endpoint = Some(address);
            }
            (None, None) => {
                config.endpoint = runtime_endpoint
                    .filter(|value| !value.trim().is_empty())
                    .map(endpoint)
                    .transpose()
                    .map_err(io::Error::other)?;
            }
        }
        if config.enabled && config.address().is_none() {
            return Err(io::Error::other(
                "The enabled proxy is missing its address.",
            ));
        }
        Ok(config)
    }

    pub fn address(&self) -> Option<&str> {
        if !self.toolbar_available() {
            return None;
        }
        self.endpoint
            .as_deref()
            .or(self.default_endpoint.as_deref())
    }

    pub fn toolbar_available(&self) -> bool {
        self.toolbar_available.unwrap_or(true)
    }

    pub fn set_address(&mut self, address: String) {
        self.endpoint = Some(address);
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
        if self.address().is_none() {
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
        let endpoint = endpoint(config.address().unwrap_or("")).map_err(io::Error::other)?;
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
    use std::collections::HashMap;
    use std::sync::Mutex;
    static POOL: OnceLock<Mutex<HashMap<(u64, bool, usize, bool), ureq::Agent>>> = OnceLock::new();

    let proxy_active = ACTIVE.get().and_then(Option::as_ref).is_some();
    let provider = crate::secure_dns::current_provider();
    let key = (seconds, redirect_error, provider, proxy_active);
    let pool = POOL.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = pool.lock() {
        if let Some(agent) = map.get(&key) {
            return agent.clone();
        }
    }

    let mut builder = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(redirect_error)
        .timeout_global(Some(Duration::from_secs(seconds)));
    let agent: ureq::Agent = if let Some(active) = ACTIVE.get().and_then(Option::as_ref) {
        builder = builder.proxy(Some(active.proxy.clone()));
        builder.build().into()
    } else {
        crate::secure_dns::agent(builder.build())
    };
    if let Ok(mut map) = pool.lock() {
        map.insert(key, agent.clone());
    }
    agent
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

#[test]
fn browser_only_install_suppresses_proxy_defaults() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(
        directory.path().join("silentfox-proxy.json"),
        r#"{"toolbar_available":false,"enabled":true}"#,
    )
    .unwrap();
    let config = Config::load_with_defaults(
        directory.path(),
        Some("https://proxy.example:8443"),
        Some("http://localhost:8080"),
    )
    .unwrap();
    assert!(!config.toolbar_available());
    assert!(!config.enabled);
    assert_eq!(config.address(), None);
}

#[test]
fn preloaded_proxy_is_off_by_default_and_respects_the_saved_configuration() {
    let directory = tempfile::tempdir().unwrap();
    let release = Some("https://proxy.example:8443");
    let runtime = Some("http://localhost:8080");
    let mut config = Config::load_with_defaults(directory.path(), release, runtime).unwrap();
    assert_eq!(config.address(), release);
    assert!(!config.enabled);
    assert!(!directory.path().join("silentfox-proxy.json").exists());
    assert!(Config::load_with_defaults(directory.path(), runtime, None).is_err());

    config.enabled = true;
    config.save(directory.path()).unwrap();
    let new_release = Some("https://other-proxy.example:8443");
    let mut config = Config::load_with_defaults(directory.path(), new_release, None).unwrap();
    assert_eq!(config.address(), new_release);
    assert!(config.enabled);

    config.set_address(runtime.unwrap().into());
    config.save(directory.path()).unwrap();
    let config = Config::load_with_defaults(directory.path(), new_release, None).unwrap();
    assert_eq!(config.address(), runtime);
    assert!(config.enabled);
}
