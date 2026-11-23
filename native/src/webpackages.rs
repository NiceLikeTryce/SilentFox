use crate::packages::Entry;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Write},
    path::PathBuf,
};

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
                        status: "Cove web tabs".into(),
                        enabled: rec.enabled,
                    });
                }
            }
        }
    }
    rows
}
pub fn changed(id: &str, enabled: bool) -> Result<(), String> {
    if !id_ok(id) {
        return Err("Invalid browser extension ID.".into());
    }
    let mut record: Installed = serde_json::from_reader(
        File::open(store()?.join(format!("{id}.json"))).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    record.enabled = enabled;
    remember(&record)
}
