//! Choose a current, verified package for SilentFox's WebView2 profile before prompting.
use crate::webpackages;
use silentfox::{
    catalog::{self, Offer},
    extensions::Addons,
};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    time::Duration,
};
use tempfile::{NamedTempFile, TempDir};
use url::Url;
use zip::ZipArchive;
pub struct Selection {
    pub folder: TempDir,
    pub permissions: Vec<String>,
    pub build: &'static str,
}
const MAX_ZIP: u64 = 32 << 20;
fn fetch(url: &str, limit: u64, addons: &Addons) -> Result<Vec<u8>, String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let mut url = Url::parse(url).map_err(|e| e.to_string())?;
    for _ in 0..4 {
        if url.scheme() != "https"
            || url.port().is_some()
            || !url.username().is_empty()
            || url.password().is_some()
            || !matches!(
                url.host_str(),
                Some(
                    "api.github.com"
                        | "github.com"
                        | "release-assets.githubusercontent.com"
                        | "objects.githubusercontent.com"
                )
            )
            || addons.blocked(&url)
        {
            return Err("Blocked package source.".into());
        }
        let mut resp = agent
            .get(url.as_str())
            .header("User-Agent", "SilentFox")
            .call()
            .map_err(|e| e.to_string())?;
        if resp.status().is_redirection() {
            let next = resp
                .headers()
                .get("Location")
                .and_then(|h| h.to_str().ok())
                .ok_or("Missing release redirect.")?;
            url = url.join(next).map_err(|e| e.to_string())?;
            continue;
        }
        if !resp.status().is_success() {
            return Err("Release download unavailable.".into());
        }
        return resp
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| e.to_string());
    }
    Err("Too many release redirects.".into())
}
fn stem<'a>(name: &'a str, suffixes: &[&str]) -> Option<&'a str> {
    suffixes.iter().find_map(|suffix| {
        name.strip_suffix(suffix)
            .filter(|base| base.is_empty() || base.ends_with(['.', '-', '_']))
            .map(|s| s.trim_end_matches(['.', '-', '_']))
    })
}
fn asset<'a>(release: &'a Value, hash: &str) -> Option<&'a Value> {
    if release["draft"] != false || release["prerelease"] != false {
        return None;
    }
    let assets = release["assets"].as_array()?;
    let firefox = assets.iter().find(|a| {
        a["digest"] == format!("sha256:{hash}")
            && a["name"].as_str().is_some_and(|s| s.ends_with(".xpi"))
    })?;
    let name = firefox["name"].as_str()?.to_ascii_lowercase();
    let base = stem(
        &name,
        &["firefox.signed.xpi", "firefox-signed.xpi", "firefox.xpi"],
    )
    .or_else(|| name.strip_suffix(".xpi"))?;
    for suffix in ["chromium.zip", "chrome.zip", "edge.zip"] {
        let mut matches = assets.iter().filter(|a| {
            a["name"]
                .as_str()
                .is_some_and(|s| stem(&s.to_ascii_lowercase(), &[suffix]) == Some(base))
        });
        if let Some(a) = matches.next() {
            return if matches.next().is_none() {
                Some(a)
            } else {
                None
            };
        }
    }
    None
}
fn download_zip(url: &str, sha: &str, size: u64, addons: &Addons) -> Result<NamedTempFile, String> {
    if !(1..=MAX_ZIP).contains(&size) || sha.len() != 64 {
        return Err("Invalid Chromium release metadata.".into());
    }
    let bytes = fetch(url, size, addons)?;
    if bytes.len() as u64 != size || format!("{:x}", Sha256::digest(&bytes)) != sha {
        return Err("Chromium archive failed its checksum.".into());
    }
    let mut file = NamedTempFile::new().map_err(|e| e.to_string())?;
    file.write_all(&bytes)
        .and_then(|_| file.flush())
        .map_err(|e| e.to_string())?;
    Ok(file)
}
// Mozilla signs its own XPI. Bind the publisher's MV3 artifact to the AMO
// identity and exact stable tag independently of the Firefox archive hash.
fn dark_reader_asset<'a>(release: &'a Value, version: &str) -> Option<&'a Value> {
    if release["draft"] != false
        || release["prerelease"] != false
        || release["tag_name"] != format!("v{version}")
    {
        return None;
    }
    let expected = format!("https://github.com/darkreader/darkreader/releases/download/v{version}/darkreader-chrome-mv3.zip");
    let mut candidates = release["assets"].as_array()?.iter().filter(|a| {
        a["name"] == "darkreader-chrome-mv3.zip" && a["browser_download_url"] == expected
    });
    let candidate = candidates.next()?;
    candidates.next().is_none().then_some(candidate)
}
fn published_zip(offer: &Offer, addons: &Addons) -> Result<Option<NamedTempFile>, String> {
    let Some(repo) = &offer.publisher_repo else {
        return Ok(None);
    };
    if !offer
        .version
        .bytes()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    {
        return Ok(None);
    }
    // This release's native artifact is independently pinned in SilentFox's original distribution.
    if offer.guid == "uBlock0@raymondhill.net"
        && repo.eq_ignore_ascii_case("gorhill/uBlock")
        && offer.version == "1.77.0"
    {
        return download_zip("https://github.com/gorhill/uBlock/releases/download/1.77.0/uBlock0_1.77.0.chromium.zip","914f33995161f6c931a07390cd8d5985bf23f10299369c642a8bfb8e298ec8ab",6225338,addons).map(Some);
    }
    let dark_reader = offer.guid == "addon@darkreader.org" && repo == "darkreader/darkreader";
    if dark_reader
        && offer.version == "4.9.135"
        && offer.package_hash()
            == "bfed4591d6cc69857f5ed33a2d3cbfbc5811d5b92c4323d0735d2f1757e2dce4"
    {
        return download_zip(
            "https://github.com/darkreader/darkreader/releases/download/v4.9.135/darkreader-chrome-mv3.zip",
            "6c59ba11f9733f6f1ba42e79113e2bf764c41f9d50103b527af736f55fbccf47",
            850821, addons,
        ).map(Some);
    }
    let tags = if dark_reader {
        vec![format!("tags/v{}", offer.version)]
    } else {
        vec![
            format!("tags/{}", offer.version),
            format!("tags/v{}", offer.version),
            "latest".into(),
        ]
    };
    for tag in tags {
        let Ok(bytes) = fetch(
            &format!("https://api.github.com/repos/{repo}/releases/{tag}"),
            2 << 20,
            addons,
        ) else {
            continue;
        };
        let info: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        let selected = if dark_reader {
            dark_reader_asset(&info, &offer.version)
        } else {
            asset(&info, offer.package_hash())
        };
        let Some(a) = selected else {
            continue;
        };
        let url = a["browser_download_url"]
            .as_str()
            .ok_or("Missing release URL.")?;
        let u = Url::parse(url).map_err(|e| e.to_string())?;
        if u.host_str() != Some("github.com")
            || !u
                .path()
                .to_ascii_lowercase()
                .starts_with(&format!("/{repo}/releases/download/").to_ascii_lowercase())
        {
            return Err("Unexpected release origin.".into());
        }
        let sha = a["digest"]
            .as_str()
            .and_then(|s| s.strip_prefix("sha256:"))
            .ok_or("Missing Chromium checksum.")?;
        return download_zip(url, sha, a["size"].as_u64().unwrap_or(0), addons).map(Some);
    }
    Ok(None)
}
fn meets_minimum(manifest: &Value, runtime: &str) -> bool {
    let Some(minimum) = manifest.get("minimum_chrome_version") else {
        return true;
    };
    fn parts(value: &str) -> Option<[u32; 4]> {
        let mut out = [0; 4];
        for (i, p) in value.split('.').enumerate() {
            *out.get_mut(i)? = p.parse().ok()?;
        }
        Some(out)
    }
    minimum
        .as_str()
        .and_then(parts)
        .zip(runtime.split_whitespace().next().and_then(parts))
        .is_some_and(|(min, current)| current >= min)
}
fn chromium(path: &Path, offer: &Offer, runtime: &str) -> Result<Selection, String> {
    let mut zip =
        ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let manifests: Vec<_> = zip
        .file_names()
        .filter(|n| {
            *n == "manifest.json" || (n.matches('/').count() == 1 && n.ends_with("/manifest.json"))
        })
        .map(str::to_owned)
        .collect();
    let [entry] = manifests.as_slice() else {
        return Err("Ambiguous Chromium manifest.".into());
    };
    let mut raw = Vec::new();
    zip.by_name(entry)
        .map_err(|e| e.to_string())?
        .take(524289)
        .read_to_end(&mut raw)
        .map_err(|e| e.to_string())?;
    if raw.len() > 524288 {
        return Err("Manifest is too large.".into());
    }
    let mut manifest: Value = serde_json::from_slice(&raw).map_err(|e| e.to_string())?;
    if !meets_minimum(&manifest, runtime)
        || manifest["version"] != offer.version
        || !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3))
        || manifest.get("key").is_some()
        || manifest.get("experiment_apis").is_some()
    {
        return Err("Incompatible Chromium manifest.".into());
    }
    if let Some(id) = manifest
        .pointer("/browser_specific_settings/gecko/id")
        .and_then(Value::as_str)
    {
        if id != offer.guid {
            return Err("Chromium package identity mismatch.".into());
        }
    }
    let prefix = entry.strip_suffix("manifest.json").unwrap();
    manifest.as_object_mut().unwrap().remove("update_url");
    let permissions = webpackages::permissions(&manifest);
    let folder = webpackages::prepare(path, &manifest, prefix)?;
    Ok(Selection {
        folder,
        permissions,
        build: "Publisher’s Chromium build",
    })
}
pub fn select(offer: &Offer, addons: &Addons, runtime: &str) -> Result<Selection, String> {
    let preferred = published_zip(offer, addons).and_then(|package| {
        package
            .map(|file| chromium(file.path(), offer, runtime))
            .transpose()
    });
    if let Ok(Some(selection)) = preferred {
        return Ok(selection);
    }
    let xpi = catalog::download(offer, addons)?;
    let Some(manifest) =
        webpackages::web_manifest(xpi.path()).filter(|m| meets_minimum(m, runtime))
    else {
        return Err(match preferred {
            Err(e) => format!("Could not verify a compatible build of {}: {e}", offer.name),
            _ => format!(
                "No verified build of {} is compatible with SilentFox.",
                offer.name
            ),
        });
    };
    let permissions = webpackages::permissions(&manifest);
    let folder = webpackages::prepare(xpi.path(), &manifest, "")?;
    Ok(Selection {
        folder,
        permissions,
        build: "Compatible Mozilla package",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn dark_reader_selects_only_the_matching_stable_mv3_release() {
        let mut r = json!({"draft":false,"prerelease":false,"tag_name":"v5.0","assets":[
            {"name":"darkreader-chrome.zip"},
            {"name":"darkreader-chrome-mv3.zip","browser_download_url":"https://github.com/darkreader/darkreader/releases/download/v5.0/darkreader-chrome-mv3.zip"}
        ]});
        assert!(dark_reader_asset(&r, "5.0").is_some());
        assert!(dark_reader_asset(&r, "4.9").is_none());
        r["prerelease"] = json!(true);
        assert!(dark_reader_asset(&r, "5.0").is_none());
        r["prerelease"] = json!(false);
        r["assets"][1]["browser_download_url"] = json!("https://example.com/other.zip");
        assert!(dark_reader_asset(&r, "5.0").is_none());
    }
    fn release() -> Value {
        json!({"draft":false,"prerelease":false,"assets":[{"name":"tool_1.firefox.signed.xpi","digest":"sha256:abc"},{"name":"different_1.chromium.zip"},{"name":"tool_1.chrome.zip"},{"name":"tool_1.chromium.zip"}]})
    }
    #[test]
    fn chooses_the_paired_chromium_build() {
        assert_eq!(
            asset(&release(), "abc").unwrap()["name"],
            "tool_1.chromium.zip"
        );
    }
    #[test]
    fn refuses_unverified_or_ambiguous_releases() {
        let mut r = release();
        assert!(asset(&r, "other").is_none());
        r["assets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name":"tool_1.chromium.zip"}));
        assert!(asset(&r, "abc").is_none());
        r["prerelease"] = json!(true);
        assert!(asset(&r, "abc").is_none());
    }
    #[test]
    fn minimum_engine_version_is_numeric() {
        let m = json!({"minimum_chrome_version":"100.1"});
        assert!(meets_minimum(&m, "101.0.0.1"));
        assert!(!meets_minimum(&m, "99.9"));
        assert!(!meets_minimum(&m, "100.0.10"));
    }
}
