use cove_native::extensions::Addons;
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use zip::ZipArchive;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the Discogs Firefox example"]
    fn package_survives_restart_and_can_be_disabled_and_removed() {
        let dir = std::env::temp_dir().join(format!(
            "cove-package-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut p = Packages::new(dir.clone());
        let xpi = PathBuf::from(std::env::var_os("COVE_TEST_XPI").unwrap());
        assert!(p.install(&xpi).unwrap().address("disc test").is_ok());
        let mut reopened = Packages::new(dir.clone());
        assert!(reopened.refresh().unwrap().address("disc test").is_ok());
        let key = reopened.entries[0].key.clone();
        assert!(reopened
            .change(&key, false)
            .unwrap()
            .address("disc test")
            .is_err());
        assert!(p.refresh().unwrap().address("disc test").is_err());
        assert!(p.change(&key, false).unwrap().address("disc test").is_ok());
        assert!(p.change(&key, true).unwrap().address("disc test").is_err());
        fs::remove_file(dir.join("store.lock")).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}

#[derive(Clone)]
pub struct Entry {
    pub key: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub status: String,
    pub enabled: bool,
}
pub struct Packages {
    dir: PathBuf,
    pub entries: Vec<Entry>,
    pub base: Addons,
}
pub fn metadata(path: &Path) -> Result<(String, String, String), String> {
    let f = File::open(path).map_err(|e| e.to_string())?;
    if f.metadata().map_err(|e| e.to_string())?.len() > 16 << 20 {
        return Err("Package exceeds 16 MiB.".into());
    }
    manifest_metadata(f)
}
pub fn firefox_metadata(path: &Path) -> Result<(String, String, String), String> {
    manifest_metadata(File::open(path).map_err(|e| e.to_string())?)
}
fn manifest_metadata(f: File) -> Result<(String, String, String), String> {
    let mut z = ZipArchive::new(f).map_err(|e| e.to_string())?;
    let mut b = Vec::new();
    z.by_name("manifest.json")
        .map_err(|e| e.to_string())?
        .take(524289)
        .read_to_end(&mut b)
        .map_err(|e| e.to_string())?;
    if b.len() > 524288 {
        return Err("Manifest exceeds 512 KiB.".into());
    }
    let v: Value = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    let name = v["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or("Missing extension name.")?;
    let id = v
        .pointer("/browser_specific_settings/gecko/id")
        .or_else(|| v.pointer("/applications/gecko/id"))
        .and_then(Value::as_str)
        .unwrap_or(name);
    Ok((
        id.to_owned(),
        name.chars().take(120).collect(),
        v["version"]
            .as_str()
            .ok_or("Missing version.")?
            .chars()
            .take(30)
            .collect(),
    ))
}
pub fn edition_entries(root: &Path) -> Vec<Entry> {
    let mut rows = Vec::new();
    if let Some(v) = fs::read(root.join("full-extensions/uBlock0.chromium/manifest.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .filter(|_| !crate::webpackages::bundled_removed())
    {
        rows.push(Entry {
            key: "web:ubo".into(),
            id: "web:ubo".into(),
            name: "uBlock Origin".into(),
            version: v["version"].as_str().unwrap_or("").into(),
            status: "Cove web tabs".into(),
            enabled: !crate::private_window() && crate::webpackages::bundled_enabled(),
        });
    }
    let queue = crate::gecko_switch::pending(&root.join("profile")).unwrap_or_default();
    if let Some(v) = fs::read(root.join("profile/extensions.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
    {
        for a in v["addons"].as_array().into_iter().flatten().filter(|a| {
            a["type"] == "extension" && a["location"] == "app-profile" && a["hidden"] != true
        }) {
            let Some(id) = a["id"].as_str() else { continue };
            rows.push(Entry {
                key: format!("gecko:{id}"),
                id: id.into(),
                name: a
                    .pointer("/defaultLocale/name")
                    .and_then(Value::as_str)
                    .unwrap_or(id)
                    .into(),
                version: a["version"].as_str().unwrap_or("").into(),
                status: if let Some(on) = queue.get(id) {
                    format!(
                        "Cove Firefox Edition · {} at next start",
                        if *on { "Enable" } else { "Disable" }
                    )
                } else {
                    "Cove Firefox Edition".into()
                },
                enabled: queue
                    .get(id)
                    .copied()
                    .unwrap_or_else(|| a["active"].as_bool().unwrap_or(false)),
            });
        }
    }
    rows
}
impl Packages {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            entries: vec![],
            base: Addons::default(),
        }
    }
    fn lock(&self) -> Result<File, String> {
        fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.dir.join("store.lock"))
            .map_err(|e| e.to_string())?;
        f.lock().map_err(|e| e.to_string())?;
        Ok(f)
    }
    pub fn refresh(&mut self) -> Result<Addons, String> {
        if !self.dir.exists() {
            return Ok(self.base.clone());
        }
        let _lock = self.lock()?;
        self.scan()
    }
    fn scan(&mut self) -> Result<Addons, String> {
        let mut engine = self.base.clone();
        let mut entries = vec![];
        let mut paths = vec![];
        for item in fs::read_dir(&self.dir).map_err(|e| e.to_string())? {
            let item = item.map_err(|e| e.to_string())?;
            if item.file_type().map_err(|e| e.to_string())?.is_file()
                && matches!(
                    item.path().extension().and_then(|x| x.to_str()),
                    Some("xpi" | "disabled")
                )
            {
                paths.push(item.path());
            }
        }
        paths.sort();
        for p in paths {
            let key = p.file_stem().unwrap().to_string_lossy().into_owned();
            let enabled = p.extension().unwrap() == "xpi";
            let (id, name, version) = metadata(&p).unwrap_or_else(|e| {
                (
                    key.clone(),
                    format!("Unreadable package ({e})"),
                    String::new(),
                )
            });
            let status = if enabled {
                engine
                    .install(&p)
                    .unwrap_or_else(|e| format!("Inactive: {e}"))
            } else {
                "Disabled".into()
            };
            entries.push(Entry {
                key,
                id,
                name,
                version,
                status,
                enabled,
            });
        }
        self.entries = entries;
        Ok(engine)
    }
    pub fn install(&mut self, source: &Path) -> Result<Addons, String> {
        let _lock = self.lock()?;
        let mut probe = self.scan()?;
        if self.entries.len() >= 32 {
            return Err("Cove supports 32 installed packages.".into());
        }
        let key = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
            .to_string();
        let temp = self.dir.join(format!("{key}.tmp"));
        let result = (|| {
            let mut out = File::create_new(&temp).map_err(|e| e.to_string())?;
            let f = File::open(source).map_err(|e| e.to_string())?;
            if io::copy(&mut f.take((16 << 20) + 1), &mut out).map_err(|e| e.to_string())?
                > 16 << 20
            {
                return Err("Package exceeds 16 MiB.".to_owned());
            }
            drop(out);
            let (id, _, _) = metadata(&temp)?;
            if self.entries.iter().any(|e| e.id == id) {
                return Err("This extension is already installed.".into());
            }
            probe.install(&temp)?;
            fs::rename(&temp, self.dir.join(format!("{key}.xpi"))).map_err(|e| e.to_string())?;
            self.scan()
        })();
        if result.is_err() {
            let _ = fs::remove_file(temp);
        }
        result
    }
    pub fn set_enabled(&mut self, key: &str, enabled: bool) -> Result<Addons, String> {
        self.edit_entry(key, false, Some(enabled))
    }
    pub fn change(&mut self, key: &str, remove: bool) -> Result<Addons, String> {
        self.edit_entry(key, remove, None)
    }
    fn edit_entry(
        &mut self,
        key: &str,
        remove: bool,
        target: Option<bool>,
    ) -> Result<Addons, String> {
        let _lock = self.lock()?;
        let current = self.scan()?;
        let row = self
            .entries
            .iter()
            .find(|e| e.key == key)
            .ok_or("Extension no longer exists.")?;
        let path = self
            .dir
            .join(key)
            .with_extension(if row.enabled { "xpi" } else { "disabled" });
        if target == Some(row.enabled) {
            return Ok(current);
        }
        if remove {
            fs::remove_file(path)
        } else {
            fs::rename(
                &path,
                path.with_extension(if row.enabled { "disabled" } else { "xpi" }),
            )
        }
        .map_err(|e| e.to_string())?;
        self.scan()
    }
}
