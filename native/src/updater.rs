use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::time::{Duration, Instant};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const RELEASES_API: &str = "https://api.github.com/repos/NiceLikeTryce/SilentFox/releases/latest";
const TAGS_API: &str = "https://api.github.com/repos/NiceLikeTryce/SilentFox/tags?per_page=1";
pub const RELEASES_PAGE: &str = "https://github.com/NiceLikeTryce/SilentFox/releases";

#[derive(Clone, Debug, Serialize)]
pub struct UpdateStatus {
    pub state: String, // "idle" | "checking" | "up_to_date" | "available" | "downloading" | "installed" | "error"
    pub current_version: String,
    pub latest_version: Option<String>,
    pub notes: String,
    pub download_url: Option<String>,
    pub message: String,
    pub progress: Option<u8>,
    pub checked_at: Option<String>,
}

impl Default for UpdateStatus {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: None,
            notes: String::new(),
            download_url: None,
            message: format!("SilentFox {CURRENT_VERSION} is installed."),
            progress: None,
            checked_at: None,
        }
    }
}

pub fn local_time_label() -> String {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct SystemTime {
        wYear: u16,
        wMonth: u16,
        wDayOfWeek: u16,
        wDay: u16,
        wHour: u16,
        wMinute: u16,
        wSecond: u16,
        wMilliseconds: u16,
    }
    extern "system" {
        fn GetLocalTime(lpSystemTime: *mut SystemTime);
    }
    let mut st = SystemTime {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    unsafe { GetLocalTime(&mut st) };
    let (hour12, period) = match st.wHour {
        0 => (12, "AM"),
        1..=11 => (st.wHour, "AM"),
        12 => (12, "PM"),
        h => (h - 12, "PM"),
    };
    format!("{hour12}:{:02} {period}", st.wMinute)
}

fn parse_semver(tag: &str) -> Option<(u32, u32, u32)> {
    let clean = tag.trim().trim_start_matches(['v', 'V']);
    let mut parts = clean.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u32>().ok()?;
    let patch_raw = parts.next().unwrap_or("0");
    let patch_digits: String = patch_raw.chars().take_while(|c| c.is_ascii_digit()).collect();
    let patch = patch_digits.parse::<u32>().unwrap_or(0);
    Some((major, minor, patch))
}

pub fn check_latest() -> UpdateStatus {
    let checked_at = Some(local_time_label());
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(10)))
        .build()
        .new_agent();

    let resp = agent
        .get(RELEASES_API)
        .header("User-Agent", &format!("SilentFox/{CURRENT_VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .call();

    match resp {
        Ok(mut r) => {
            if let Ok(body) = r.body_mut().read_to_string() {
                if let Ok(json) = serde_json::from_str::<Value>(&body) {
                    let tag = json["tag_name"].as_str().unwrap_or("").trim();
                    let notes = json["body"].as_str().unwrap_or("").trim().to_owned();
                    let asset_url = json["assets"]
                        .as_array()
                        .and_then(|arr| {
                            arr.iter()
                                .find(|a| {
                                    a["name"].as_str().is_some_and(|n| {
                                        let lower = n.to_ascii_lowercase();
                                        lower.contains("setup") && lower.ends_with(".exe")
                                    })
                                })
                                .or_else(|| {
                                    arr.iter().find(|a| {
                                        a["name"]
                                            .as_str()
                                            .is_some_and(|n| n.to_ascii_lowercase().ends_with(".exe"))
                                    })
                                })
                                .and_then(|a| a["browser_download_url"].as_str())
                        })
                        .or_else(|| json["html_url"].as_str())
                        .map(str::to_owned);
                    return compare_versions(tag, notes, asset_url, checked_at);
                }
            }
        }
        Err(ureq::Error::StatusCode(404)) => {
            if let Ok(mut r) = agent
                .get(TAGS_API)
                .header("User-Agent", &format!("SilentFox/{CURRENT_VERSION}"))
                .call()
            {
                if let Ok(body) = r.body_mut().read_to_string() {
                    if let Ok(Value::Array(tags)) = serde_json::from_str::<Value>(&body) {
                        if let Some(tag) = tags.first().and_then(|t| t["name"].as_str()) {
                            return compare_versions(
                                tag,
                                String::new(),
                                Some(RELEASES_PAGE.into()),
                                checked_at,
                            );
                        }
                    }
                }
            }
            return UpdateStatus {
                state: "up_to_date".into(),
                current_version: CURRENT_VERSION.into(),
                latest_version: Some(CURRENT_VERSION.into()),
                notes: String::new(),
                download_url: None,
                message: "You are running the latest version of SilentFox.".into(),
                progress: None,
                checked_at,
            };
        }
        Err(_) => {
            return UpdateStatus {
                state: "error".into(),
                current_version: CURRENT_VERSION.into(),
                latest_version: None,
                notes: String::new(),
                download_url: None,
                message: "Could not reach the update server. Check your connection and try again."
                    .into(),
                progress: None,
                checked_at,
            };
        }
    }

    UpdateStatus {
        state: "up_to_date".into(),
        current_version: CURRENT_VERSION.into(),
        latest_version: Some(CURRENT_VERSION.into()),
        notes: String::new(),
        download_url: None,
        message: "You are running the latest version of SilentFox.".into(),
        progress: None,
        checked_at,
    }
}

fn compare_versions(
    tag: &str,
    notes: String,
    download_url: Option<String>,
    checked_at: Option<String>,
) -> UpdateStatus {
    let cur = parse_semver(CURRENT_VERSION).unwrap_or((0, 2, 0));
    let latest = parse_semver(tag);
    match latest {
        Some(ver) if ver > cur => {
            let clean = tag.trim_start_matches(['v', 'V']).to_owned();
            UpdateStatus {
                state: "available".into(),
                current_version: CURRENT_VERSION.into(),
                latest_version: Some(clean.clone()),
                notes,
                download_url,
                message: format!("Version {clean} is ready to download and install."),
                progress: None,
                checked_at,
            }
        }
        _ => UpdateStatus {
            state: "up_to_date".into(),
            current_version: CURRENT_VERSION.into(),
            latest_version: Some(CURRENT_VERSION.into()),
            notes: String::new(),
            download_url: None,
            message: "You are running the latest version of SilentFox.".into(),
            progress: None,
            checked_at,
        },
    }
}

pub fn download_and_run_with_progress(
    url: &str,
    mut on_progress: impl FnMut(Option<u8>),
) -> Result<String, String> {
    if !url.starts_with("https://github.com/NiceLikeTryce/SilentFox/")
        && !url.starts_with("https://objects.githubusercontent.com/")
    {
        return Err("Update URL is not from the official SilentFox repository.".into());
    }
    if !url.to_ascii_lowercase().ends_with(".exe") {
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn();
        return Ok("Opened the SilentFox Releases page.".into());
    }
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(120)))
        .build()
        .new_agent();
    let mut resp = agent
        .get(url)
        .header("User-Agent", &format!("SilentFox/{CURRENT_VERSION}"))
        .call()
        .map_err(|e| e.to_string())?;
    let total = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0);
    let mut reader = resp.body_mut().as_reader();
    let mut bytes = Vec::with_capacity(total.map(|n| n.min(64 * 1024 * 1024) as usize).unwrap_or(0));
    let mut buf = [0u8; 64 * 1024];
    let mut received: u64 = 0;
    let mut last_pct: Option<u8> = None;
    let mut last_emit = Instant::now();
    on_progress(total.map(|_| 0));
    loop {
        let n = reader.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&buf[..n]);
        received += n as u64;
        if let Some(total) = total {
            let pct = ((received.saturating_mul(100)) / total).min(99) as u8;
            if last_pct.is_none_or(|p| pct >= p.saturating_add(2))
                || last_emit.elapsed() >= Duration::from_millis(80)
            {
                last_pct = Some(pct);
                last_emit = Instant::now();
                on_progress(Some(pct));
            }
        } else if last_emit.elapsed() >= Duration::from_millis(120) {
            last_emit = Instant::now();
            on_progress(None);
        }
    }
    on_progress(Some(100));
    let dest = std::env::temp_dir().join("SilentFoxSetup-Update.exe");
    std::fs::write(&dest, &bytes).map_err(|e| e.to_string())?;
    std::process::Command::new(&dest)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok("Update installer launched! Follow the prompt to finish updating.".into())
}
