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
    #[serde(default)]
    pub registered_path: Option<PathBuf>,
    #[serde(default)]
    pub note: Option<String>,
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
fn installed(store: &Path) -> Vec<Installed> {
    let Ok(directory) = fs::read_dir(store) else {
        return Vec::new();
    };
    directory
        .flatten()
        .filter_map(|item| {
            let path = item.path();
            if path.extension()? != "json" {
                return None;
            }
            let record: Installed = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
            (id_ok(&record.id) && path.file_stem()? == record.id.as_str()).then_some(record)
        })
        .collect()
}

pub fn moved_packages() -> Vec<(Installed, PathBuf)> {
    let Ok(store) = store() else {
        return Vec::new();
    };
    installed(&store)
        .into_iter()
        .filter_map(|record| {
            if !record.enabled
                || !record.folder.starts_with("addon-")
                || !safe_name(&record.folder)
                || record.folder.contains('/')
            {
                return None;
            }
            let folder = store.join(&record.folder);
            (record.registered_path.as_ref() != Some(&folder)
                && folder.join("manifest.json").is_file())
            .then_some((record, folder))
        })
        .collect()
}

pub fn remember_move(record: &Installed, old_id: &str) -> Result<(), String> {
    remember(record)?;
    if old_id != record.id && id_ok(old_id) {
        let store = store()?;
        fs::rename(
            store.join(format!("{old_id}.json")),
            store.join(format!("{old_id}.relocated")),
        )
        .map_err(|error| error.to_string())?;
    }
    Ok(())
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
    store()
        .ok()
        .into_iter()
        .flat_map(|store| installed(&store))
        .map(|rec| Entry {
            key: format!("engine:{}", rec.id),
            id: rec.guid,
            name: rec.name,
            version: rec.version,
            status: rec
                .note
                .unwrap_or_else(|| "SilentFox web tabs".into()),
            enabled: rec.enabled,
        })
        .collect()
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
fn extension_dir_and_id(row: &Entry) -> Option<(PathBuf, Option<String>)> {
    let store = store().ok()?;
    if row.key == "web:ubo" {
        return Some((store.with_file_name("uBlock0.chromium"), None));
    }
    let id = row.key.strip_prefix("engine:").filter(|s| id_ok(s))?;
    let r: Installed =
        serde_json::from_reader(File::open(store.join(format!("{id}.json"))).ok()?).ok()?;
    if r.id != id
        || !r.folder.starts_with("addon-")
        || !r
            .folder
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return None;
    }
    Some((store.join(r.folder), Some(id.to_owned())))
}

fn resolve_manifest_page(row: &Entry, keys: &[&str]) -> Option<OptionsPage> {
    if !row.enabled {
        return None;
    }
    let (dir, runtime_id) = extension_dir_and_id(row)?;
    let manifest: Value =
        serde_json::from_reader(File::open(dir.join("manifest.json")).ok()?).ok()?;
    let base = Url::from_directory_path(&dir).ok()?;
    let root = dir.canonicalize().ok()?;
    for key in keys {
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

pub fn options_page(row: &Entry) -> Option<OptionsPage> {
    resolve_manifest_page(
        row,
        &[
            "/options_ui/page",
            "/options_page",
            "/action/default_popup",
            "/browser_action/default_popup",
            "/page_action/default_popup",
        ],
    )
}

pub fn popup_page(row: &Entry) -> Option<OptionsPage> {
    resolve_manifest_page(
        row,
        &[
            "/action/default_popup",
            "/browser_action/default_popup",
            "/page_action/default_popup",
            "/options_ui/page",
            "/options_page",
        ],
    )
}

pub fn icon_bitmap(row: &Entry) -> Option<crate::home_page::Bitmap> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<String, Option<crate::home_page::Bitmap>>>> =
        OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&row.key) {
            return hit.clone();
        }
    }

    let decoded = (|| -> Option<crate::home_page::Bitmap> {
        let (dir, _) = extension_dir_and_id(row)?;
        let manifest: Value =
            serde_json::from_reader(File::open(dir.join("manifest.json")).ok()?).ok()?;
        let root = dir.canonicalize().ok()?;
        let base = Url::from_directory_path(&dir).ok()?;

        let mut candidates: Vec<(u32, String)> = Vec::new();
        for ptr in [
            "/action/default_icon",
            "/browser_action/default_icon",
            "/page_action/default_icon",
            "/icons",
        ] {
            let Some(val) = manifest.pointer(ptr) else {
                continue;
            };
            if let Some(s) = val.as_str() {
                candidates.push((48, s.to_owned()));
            } else if let Some(map) = val.as_object() {
                for (k, v) in map {
                    if let Some(s) = v.as_str() {
                        let sz = k.parse::<u32>().unwrap_or(32);
                        candidates.push((sz, s.to_owned()));
                    }
                }
            }
        }
        // Prefer 48/64/32/128 icons closest to 48px
        candidates.sort_by_key(|(sz, _)| {
            if *sz >= 32 && *sz <= 128 {
                (*sz as i32 - 48).abs()
            } else {
                1000 + (*sz as i32 - 48).abs()
            }
        });

        for (_, raw_path) in candidates {
            let rel = raw_path.strip_prefix('/').unwrap_or(&raw_path);
            if rel.is_empty() || rel.contains([':', '\\']) {
                continue;
            }
            let Some(path) = base
                .join(rel)
                .ok()
                .and_then(|u| u.to_file_path().ok())
                .and_then(|p| p.canonicalize().ok())
                .filter(|p| p.starts_with(&root) && p.is_file())
            else {
                continue;
            };
            let Ok(bytes) = fs::read(&path) else {
                continue;
            };
            if bytes.len() > 2 << 20 {
                continue;
            }
            if rel.to_ascii_lowercase().ends_with(".svg") {
                if let Some(rgba) = crate::theme_artwork::svg_icon(&bytes, 48) {
                    return Some(crate::home_page::Bitmap::from_rgba(rgba));
                }
            } else if let Ok(img) = image::load_from_memory(&bytes) {
                let img = if img.width().max(img.height()) > 64 {
                    img.resize(64, 64, image::imageops::FilterType::Lanczos3)
                } else {
                    img
                };
                return Some(crate::home_page::Bitmap::from_rgba(img.into_rgba8()));
            }
        }
        None
    })();

    if let Ok(mut guard) = cache.lock() {
        guard.insert(row.key.clone(), decoded.clone());
    }
    decoded
}
pub const UBO: &str = "uBlock0@raymondhill.net";
const HIDE_SHORTS: &str = "{88ebde3a-4581-4c6b-8019-2a05a9e3e938}";
pub fn managed_ubo() -> Option<PathBuf> {
    let store = store().ok()?;
    installed(&store)
        .into_iter()
        .filter(|record| record.guid == UBO && record.enabled)
        .find_map(|record| {
            if !record.folder.starts_with("addon-")
                || !record.folder.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            {
                return None;
            }
            let folder = store.join(&record.folder);
            folder.join("manifest.json").is_file().then_some(folder)
        })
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
    prepare_in(&dir, path, manifest, prefix)
}

fn prepare_in(dir: &Path, path: &Path, manifest: &Value, prefix: &str) -> Result<TempDir, String> {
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

pub fn adapt_ubo_folder(folder: &Path) -> Result<(), String> {
    let path = folder.join("js").join("vapi-scripting.js");
    if !path.is_file() {
        return Ok(());
    }
    let original = fs::read_to_string(&path).map_err(|error| error.to_string())?;
    let mut modified = original.clone();
    const COMMIT_BEFORE: &str = "    const entry = contentScriptDict.get(hostname);";
    const COMMIT_AFTER: &str = "    if ( contentScriptDict.has(hostname) === false ) {\n        registerContentScript(url);\n    }\n    const entry = contentScriptDict.get(hostname);";
    if !modified.contains("contentScriptDict.has(hostname) === false") {
        modified = modified.replace(COMMIT_BEFORE, COMMIT_AFTER);
    }
    const START_BEFORE: &str = "    browser.webNavigation.onBeforeNavigate.addListener(onBeforeNavigate);";
    const START_AFTER: &str = concat!(
        "    for ( const ytHost of [\n",
        "        'https://www.youtube.com/',\n",
        "        'https://m.youtube.com/',\n",
        "        'https://music.youtube.com/',\n",
        "        'https://www.youtube-nocookie.com/',\n",
        "    ] ) {\n",
        "        registerContentScript(ytHost);\n",
        "    }\n",
        "    if ( browser.webRequest?.onBeforeRedirect ) {\n",
        "        browser.webRequest.onBeforeRedirect.addListener(details => {\n",
        "            if ( details.tabId < 0 ) { return; }\n",
        "            const dest = details.redirectUrl;\n",
        "            if ( typeof dest === 'string' && reIsHTTP.test(dest) ) {\n",
        "                registerContentScript(dest);\n",
        "            }\n",
        "        }, { urls: [ 'http://*/*', 'https://*/*' ], types: [ 'main_frame', 'sub_frame' ] });\n",
        "    }\n",
        "    browser.webNavigation.onBeforeNavigate.addListener(onBeforeNavigate);",
    );
    if !modified.contains("browser.webRequest?.onBeforeRedirect") {
        modified = modified.replace(START_BEFORE, START_AFTER);
    }
    if modified != original {
        let mut swap = tempfile::NamedTempFile::new_in(path.parent().unwrap())
            .map_err(|error| error.to_string())?;
        swap.write_all(modified.as_bytes())
            .map_err(|error| error.to_string())?;
        swap.persist(path)
            .map_err(|error| error.error.to_string())?;
    }
    Ok(())
}

pub fn adapt_package(guid: &str, version: &str, folder: &Path) -> Result<(), String> {
    if guid == UBO {
        return adapt_ubo_folder(folder);
    }
    if guid != HIDE_SHORTS || version != "1.11.0" {
        return Ok(());
    }
    // Preserve the publisher's settings and use the Chromium signatures for tab events.
    for (relative, changes) in [
        (
            "src/background/background.js",
            &[
                ("{ ...settings, loadReplace: true}", "settings"),
                (
                    "chrome.tabs.onUpdated.addListener(onTabUpdated, {",
                    "chrome.tabs.onUpdated.addListener(onTabUpdated); /*",
                ),
                (r#"urls: ["https://*.youtube.com/shorts/*"] });"#, "*/"),
            ][..],
        ),
        (
            "src/main.js",
            &[
                (
                    "active = value.hideYTShortsHome;",
                    "active = value.hideYTShortsHome ?? true;",
                ),
                (
                    "active = value.hideYTShortsVideosOnSubscriptionPage;",
                    "active = value.hideYTShortsVideosOnSubscriptionPage ?? true;",
                ),
                (
                    "active = value.hideYTShortsVideosOnSearchPage;",
                    "active = value.hideYTShortsVideosOnSearchPage ?? true;",
                ),
                (
                    "active = value.hideYTShortsVideosOnChannelPage;",
                    "active = value.hideYTShortsVideosOnChannelPage ?? true;",
                ),
            ][..],
        ),
    ] {
        let path = folder.join(relative);
        let original = fs::read_to_string(&path).map_err(|error| error.to_string())?;
        let modified = changes
            .iter()
            .fold(original.clone(), |code, (before, after)| {
                code.replace(before, after)
            });
        if modified != original {
            let mut swap = tempfile::NamedTempFile::new_in(path.parent().unwrap())
                .map_err(|error| error.to_string())?;
            swap.write_all(modified.as_bytes())
                .map_err(|error| error.to_string())?;
            swap.persist(path)
                .map_err(|error| error.error.to_string())?;
        }
    }
    Ok(())
}

fn archive_manifest(source: &Path) -> Result<(String, Value), String> {
    let mut zip = ZipArchive::new(File::open(source).map_err(|error| error.to_string())?)
        .map_err(|error| error.to_string())?;
    let entry = zip
        .file_names()
        .find(|name| name.rsplit('/').next() == Some("manifest.json") && name.split('/').count() <= 2)
        .ok_or("No package manifest found.")?
        .to_owned();
    let manifest =
        member(&mut zip, &entry, 512 * 1024).ok_or("Invalid or oversized package manifest.")?;
    let value = serde_json::from_str(&manifest).map_err(|error| error.to_string())?;
    Ok((
        entry.strip_suffix("manifest.json").unwrap().to_owned(),
        value,
    ))
}

pub fn convert_package(
    source: &Path,
    output: &Path,
    companion: Option<&Path>,
) -> Result<(), String> {
    let (_, original) = archive_manifest(source)?;
    let guid = original
        .pointer("/browser_specific_settings/gecko/id")
        .or_else(|| original.pointer("/applications/gecko/id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let version = original["version"]
        .as_str()
        .ok_or("Missing extension version.")?;
    let (package, prefix, manifest) = if let Some(companion) = companion {
        let (prefix, mut manifest) = archive_manifest(companion)?;
        if manifest["name"] != original["name"]
            || manifest["version"].as_str() != Some(version)
            || !matches!(manifest["manifest_version"].as_u64(), Some(2 | 3))
            || manifest.get("browser_specific_settings").is_some()
            || manifest.get("experiment_apis").is_some()
        {
            return Err("The Chromium companion must come from the same publisher and match the extension name and version.".into());
        }
        if guid == UBO && version == "1.77.0" {
            let mut file = File::open(companion).map_err(|error| error.to_string())?;
            if file.metadata().map_err(|error| error.to_string())?.len() != 6225338 {
                return Err("The uBlock Origin archive size does not match the official Chromium 1.77.0 release.".into());
            }
            let hash = silentfox::sha256_reader_hex(&mut file).map_err(|error| error.to_string())?;
            if hash != "914f33995161f6c931a07390cd8d5985bf23f10299369c642a8bfb8e298ec8ab"
            {
                return Err("The uBlock Origin archive checksum does not match the official Chromium 1.77.0 release.".into());
            }
        }
        manifest
            .as_object_mut()
            .ok_or("Invalid extension manifest.")?
            .remove("update_url");
        (companion, prefix, manifest)
    } else {
        let manifest = web_manifest(source).ok_or(
            "This package uses APIs SilentFox cannot convert. Supply the publisher's matching Chromium release with -ChromiumBuild.",
        )?;
        (source, String::new(), manifest)
    };
    let parent = output
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let folder = prepare_in(parent, package, &manifest, &prefix)?;
    adapt_package(guid, version, folder.path())?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|error| error.to_string())?;
    let mut archive = zip::ZipWriter::new(file.as_file_mut());
    pack_directory(&mut archive, folder.path(), folder.path())
        .map_err(|error| error.to_string())?;
    archive.finish().map_err(|error| error.to_string())?;
    file.persist_noclobber(output)
        .map_err(|error| error.error.to_string())?;
    Ok(())
}

fn pack_directory(
    archive: &mut zip::ZipWriter<&mut File>,
    root: &Path,
    dir: &Path,
) -> io::Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            pack_directory(archive, root, &path)?;
        } else {
            let name = path
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            archive.start_file(
                name,
                zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Deflated),
            )?;
            io::copy(&mut File::open(&path)?, archive)?;
        }
    }
    Ok(())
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
