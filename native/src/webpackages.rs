use crate::packages::Entry;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::TempDir;
use url::Url;
use zip::ZipArchive;

#[derive(Serialize, Deserialize, Clone)]
pub struct Installed {
    pub id: String,
    pub guid: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub folder: String,
}
fn store() -> Result<PathBuf, String> {
    std::env::current_exe()
        .map(|p| p.with_file_name("full-extensions").join("mozilla"))
        .map_err(|e| e.to_string())
}
pub fn bundled_removed() -> bool {
    store().is_ok_and(|d| d.with_file_name("ublock.removed").exists())
}
pub fn bundled_enabled() -> bool {
    if bundled_removed() {
        return false;
    }
    store()
        .ok()
        .is_none_or(|dir| !dir.with_file_name("ublock.disabled").is_file())
}
pub fn set_bundled(on: bool) -> Result<(), String> {
    let marker = store()?.with_file_name("ublock.disabled");
    if on {
        match fs::remove_file(marker) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        fs::write(marker, b"disabled\n").map_err(|e| e.to_string())
    }
}
fn id_ok(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|c| (b'a'..=b'p').contains(&c))
}
pub fn remember(record: &Installed) -> Result<(), String> {
    if !id_ok(&record.id) {
        return Err("Invalid browser extension ID.".into());
    }
    let dir = store()?;
    let mut staged = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    serde_json::to_writer(&mut staged, record).map_err(|e| e.to_string())?;
    staged.flush().map_err(|e| e.to_string())?;
    staged
        .persist(dir.join(format!("{}.json", record.id)))
        .map_err(|e| e.to_string())?;
    Ok(())
}
pub fn entries() -> Vec<Entry> {
    let mut rows = Vec::new();
    if let Ok(dir) = store().and_then(|p| fs::read_dir(p).map_err(|e| e.to_string())) {
        for item in dir.flatten() {
            let path = item.path();
            if path.extension().is_some_and(|s| s == "json") {
                if let Some(rec) = fs::read(&path)
                    .ok()
                    .and_then(|b| serde_json::from_slice::<Installed>(&b).ok())
                    .filter(|r| {
                        id_ok(&r.id) && path.file_stem().is_some_and(|s| s == r.id.as_str())
                    })
                {
                    rows.push(Entry {
                        key: format!("engine:{}", rec.id),
                        id: rec.guid,
                        name: rec.name,
                        version: rec.version,
                        status: "SilentFox web tabs".into(),
                        enabled: rec.enabled,
                    });
                }
            }
        }
    }
    rows
}
pub struct OptionsPage {
    runtime_id: Option<String>, // Bundled uBlock gets its ID when the web controller starts.
    resource: String,
}
impl OptionsPage {
    pub fn url(&self, bundled: Option<&str>) -> Option<Url> {
        let id = self
            .runtime_id
            .as_deref()
            .or(bundled)
            .filter(|s| id_ok(s))?;
        let base = Url::parse(&format!("chrome-extension://{id}/")).ok()?;
        let url = base.join(&self.resource).ok()?;
        (url.scheme() == base.scheme()
            && url.host_str() == Some(id)
            && url.port().is_none()
            && url.username().is_empty()
            && url.password().is_none())
        .then_some(url)
    }
}
pub fn options_page(row: &Entry) -> Option<OptionsPage> {
    if !row.enabled {
        return None;
    }
    let store = store().ok()?;
    let (dir, runtime_id) = if row.key == "web:ubo" {
        (store.with_file_name("uBlock0.chromium"), None)
    } else {
        let id = row.key.strip_prefix("engine:").filter(|s| id_ok(s))?;
        let r: Installed =
            serde_json::from_reader(File::open(store.join(format!("{id}.json"))).ok()?).ok()?;
        if r.id != id
            || !r.enabled
            || !r.folder.starts_with("addon-")
            || !r
                .folder
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return None;
        }
        (store.join(r.folder), Some(id.to_owned()))
    };
    let manifest: Value =
        serde_json::from_reader(File::open(dir.join("manifest.json")).ok()?).ok()?;
    let base = Url::from_directory_path(&dir).ok()?;
    let root = dir.canonicalize().ok()?;
    for key in [
        "/options_ui/page",
        "/options_page",
        "/action/default_popup",
        "/browser_action/default_popup",
        "/page_action/default_popup",
    ] {
        let Some(res) = manifest.pointer(key).and_then(Value::as_str) else {
            continue;
        };
        let res = res.strip_prefix('/').unwrap_or(res);
        if res.is_empty() || res.starts_with('/') || res.contains([':', '\\']) {
            continue;
        }
        if base
            .join(res)
            .ok()
            .and_then(|u| u.to_file_path().ok())
            .and_then(|p| p.canonicalize().ok())
            .is_some_and(|p| p.starts_with(&root) && p.is_file())
        {
            return Some(OptionsPage {
                runtime_id,
                resource: res.into(),
            });
        }
    }
    None
}
pub const UBO: &str = "uBlock0@raymondhill.net";
pub fn active_ubo() -> Option<String> {
    entries()
        .into_iter()
        .find(|e| e.id == UBO && e.enabled)
        .and_then(|e| e.key.strip_prefix("engine:").map(str::to_owned))
}
pub fn remove_bundled() -> Result<(), String> {
    fs::write(store()?.with_file_name("ublock.removed"), b"removed\n").map_err(|e| e.to_string())
}
pub fn changed(id: &str, enabled: Option<bool>) -> Result<(), String> {
    if !id_ok(id) {
        return Err("Invalid browser extension ID.".into());
    }
    let mut record: Installed = serde_json::from_reader(
        File::open(store()?.join(format!("{id}.json"))).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    if let Some(on) = enabled {
        record.enabled = on;
        return remember(&record);
    }
    let root = fs::canonicalize(store()?).map_err(|e| e.to_string())?;
    if !record.folder.starts_with("addon-")
        || !record
            .folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err("Invalid extension folder.".into());
    }
    let dir = root.join(&record.folder);
    if dir.exists() {
        if fs::canonicalize(&dir).map_err(|e| e.to_string())? != dir {
            return Err("Invalid extension folder.".into());
        }
        fs::remove_dir_all(dir).map_err(|e| e.to_string())?;
    }
    fs::remove_file(store()?.join(format!("{id}.json"))).map_err(|e| e.to_string())
}

pub fn permissions(manifest: &Value) -> Vec<String> {
    let mut access = std::collections::BTreeSet::new();
    for key in [
        "permissions",
        "host_permissions",
        "optional_permissions",
        "optional_host_permissions",
    ] {
        for p in manifest[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            access.insert(if key.starts_with("optional_") {
                format!("Optional: {p}")
            } else {
                p.to_owned()
            });
        }
    }
    for script in manifest["content_scripts"].as_array().into_iter().flatten() {
        for p in script["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
        {
            access.insert(p.to_owned());
        }
    }
    access.into_iter().collect()
}
pub fn install_lock(guid: &str) -> Result<File, String> {
    let dir = store()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("install.lock"))
        .map_err(|e| e.to_string())?;
    lock.try_lock()
        .map_err(|_| "Another SilentFox extension installation is in progress.".to_owned())?;
    if entries().iter().any(|e| e.id == guid) {
        return Err("This extension is already installed.".into());
    }
    Ok(lock)
}
fn member(z: &mut ZipArchive<File>, name: &str, limit: u64) -> Option<String> {
    let mut file = z.by_name(name).ok()?;
    if file.size() > limit {
        return None;
    }
    let mut s = String::new();
    file.by_ref().take(limit + 1).read_to_string(&mut s).ok()?;
    if s.len() as u64 > limit {
        return None;
    }
    Some(s)
}
/// Only adapt an MV3 background when the publisher shipped a corresponding Chromium worker.
/// Firefox-specific APIs are handled by Gecko.
pub fn web_manifest(path: &Path) -> Option<Value> {
    let mut z = ZipArchive::new(File::open(path).ok()?).ok()?;
    let mut m: Value = serde_json::from_str(&member(&mut z, "manifest.json", 512 * 1024)?).ok()?;
    let version = m["manifest_version"].as_u64()?;
    if !matches!(version, 2 | 3) || m.get("key").is_some() || m.get("experiment_apis").is_some() {
        return None;
    }
    if m.get("sidebar_action").is_some()
        || ![
            "content_scripts",
            "browser_action",
            "page_action",
            "action",
            "background",
            "declarative_net_request",
        ]
        .iter()
        .any(|k| m.get(*k).is_some())
    {
        return None;
    }
    for key in ["permissions", "optional_permissions"] {
        for p in m[key].as_array().into_iter().flatten() {
            let permission = p.as_str()?;
            if version == 2
                && (permission == "<all_urls>"
                    || ["https://", "http://", "*://"]
                        .iter()
                        .any(|scheme| permission.starts_with(scheme)))
            {
                continue;
            }
            if !matches!(
                permission,
                "storage"
                    | "declarativeNetRequest"
                    | "declarativeNetRequestFeedback"
                    | "declarativeNetRequestWithHostAccess"
                    | "tabs"
                    | "activeTab"
                    | "alarms"
                    | "scripting"
                    | "contextMenus"
                    | "unlimitedStorage"
            ) {
                return None;
            }
        }
    }
    if let Some(worker) = m
        .pointer("/background/service_worker")
        .and_then(Value::as_str)
    {
        z.by_name(worker).ok()?;
    } else if version == 3 && m.get("background").is_some() {
        let scripts = m.pointer("/background/scripts")?.as_array()?;
        let worker = member(&mut z, "background.js", 65536)?;
        let mut expected = Vec::new();
        for script in scripts {
            expected.push(format!(
                "importScripts({});",
                serde_json::to_string(script.as_str()?).ok()?
            ));
        }
        if expected.is_empty()
            || !worker
                .lines()
                .map(str::trim)
                .filter(|line| !line.is_empty())
                .eq(expected.iter().map(String::as_str))
        {
            return None;
        }
        m["background"] = serde_json::json!({"service_worker":"background.js"});
    }
    let object = m.as_object_mut()?;
    object.remove("browser_specific_settings");
    object.remove("applications");
    object.remove("update_url");
    Some(m)
}
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 1024
        && name.split('/').all(|part| {
            let stem = part.split('.').next().unwrap_or("").to_ascii_uppercase();
            !part.is_empty()
                && !part.ends_with(['.', ' '])
                && !part
                    .chars()
                    .any(|c| c.is_control() || "\\:<>|\"?*".contains(c))
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "NUL" | "AUX" | "CONIN$" | "CONOUT$"
                )
                && !((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.chars().nth(3).is_some_and(|c| c.is_numeric()))
        })
}
pub fn prepare(path: &Path, manifest: &Value, prefix: &str) -> Result<TempDir, String> {
    let dir = store()?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let tmp = tempfile::Builder::new()
        .prefix("addon-")
        .tempdir_in(dir)
        .map_err(|e| e.to_string())?;
    let mut z =
        ZipArchive::new(File::open(path).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    if z.len() > 4096 {
        return Err("Too many package files.".into());
    }
    let mut total = 0u64;
    for i in 0..z.len() {
        let mut file = z.by_index(i).map_err(|e| e.to_string())?;
        let name = file.name().trim_end_matches('/');
        if !safe_name(name) || file.is_symlink() {
            return Err("Unexpected package path.".into());
        }
        if file.is_dir() {
            continue;
        }
        let name = name
            .strip_prefix(prefix)
            .ok_or("Unexpected files outside the extension directory.")?;
        if name.eq_ignore_ascii_case("manifest.json")
            || name.to_ascii_lowercase().starts_with("meta-inf/")
        {
            continue;
        }
        let target = tmp.path().join(name);
        fs::create_dir_all(target.parent().unwrap()).map_err(|e| e.to_string())?;
        let mut dst = File::create_new(target).map_err(|e| e.to_string())?;
        let size = file.size();
        if size > 32 * 1024 * 1024 - total {
            return Err("Unpacked extension is too large.".into());
        }
        let n = io::copy(&mut file.by_ref().take(size + 1), &mut dst).map_err(|e| e.to_string())?;
        if n != size {
            return Err("Invalid package length.".into());
        }
        total += n;
    }
    fs::write(
        tmp.path().join("manifest.json"),
        serde_json::to_vec(manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    Ok(tmp)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn package_paths_stay_inside_the_extension_directory() {
        for path in [
            "../outside",
            "a/../../b",
            "/b",
            "C:/test",
            "a:b",
            "NUL.txt",
            "COM1/a",
            "a\\b",
            "a/b.",
        ] {
            assert!(!safe_name(path), "{path}")
        }
        assert!(safe_name("data/icons/16.png"));
    }
    #[test]
    fn only_a_matching_worker_replaces_firefox_background_scripts() {
        fn manifest_for(worker: &str) -> Option<Value> {
            let mut f = tempfile::NamedTempFile::new().unwrap();
            {
                let mut zip = zip::ZipWriter::new(&mut f);
                let options = zip::write::SimpleFileOptions::default();
                zip.start_file("manifest.json", options).unwrap();
                zip.write_all(br#"{"manifest_version":3,"permissions":["storage"],"background":{"scripts":["lib/a.js"]}}"#).unwrap();
                zip.start_file("background.js", options).unwrap();
                zip.write_all(worker.as_bytes()).unwrap();
                zip.finish().unwrap();
            }
            web_manifest(f.path())
        }
        assert_eq!(
            manifest_for(r#"importScripts("lib/a.js");"#).unwrap()["background"]["service_worker"],
            "background.js"
        );
        assert!(manifest_for(r#"importScripts("lib/b.js");"#).is_none());
    }
}
