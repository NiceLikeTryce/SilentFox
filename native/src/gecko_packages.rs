//! Schedule add-on operations for SilentFox's packaged Firefox using its distribution policy.
use crate::packages::Entry;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
};
#[derive(Serialize, Deserialize)]
struct Record {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    remove: bool,
}
fn directory(root: &Path) -> PathBuf {
    root.join("profile").join("silentfox-addon-requests")
}
fn digest(path: &Path) -> Option<[u8; 32]> {
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path).ok()?, &mut hash).ok()?;
    Some(hash.finalize().into())
}
fn staged_path(s: &str) -> Option<PathBuf> {
    if s.starts_with("file:") {
        url::Url::parse(s).ok()?.to_file_path().ok()
    } else {
        Some(PathBuf::from(s))
    }
}
fn record_dir(base: &Path, id: &str) -> PathBuf {
    base.join(format!("{:x}", Sha256::digest(id.as_bytes())))
}
fn policy_path(root: &Path) -> PathBuf {
    root.join("runtime/distribution/policies.json")
}
fn read(path: &Path) -> io::Result<Value> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}
fn save(path: &Path, v: &impl Serialize) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer_pretty(&mut file, v)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
fn array<'a>(v: &'a mut Value, key: &str) -> io::Result<&'a mut Vec<Value>> {
    let obj = v
        .as_object_mut()
        .ok_or_else(|| io::Error::other("Invalid extension policy."))?;
    obj.entry(key)
        .or_insert_with(|| json!([]))
        .as_array_mut()
        .ok_or_else(|| io::Error::other("Invalid extension policy list."))
}
#[cfg(test)]
fn request(
    root: &Path,
    id: &str,
    name: &str,
    version: &str,
    source: Option<&Path>,
) -> io::Result<()> {
    let base = directory(root);
    fs::create_dir_all(&base)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(base.join("requests.lock"))?;
    lock.lock()?;
    let policy_file = policy_path(root);
    let mut doc = match read(&policy_file) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            serde_json::from_str(include_str!("../../src/policies.json"))?
        }
        Err(e) => return Err(e),
    };
    let rules = &doc["policies"];
    let settings = &rules["ExtensionSettings"];
    let mode = settings
        .get(id)
        .or_else(|| settings.get("*"))
        .and_then(|s| s["installation_mode"].as_str());
    if matches!(
        mode,
        Some("blocked" | "force_installed" | "normal_installed")
    ) || rules
        .pointer("/Extensions/Locked")
        .and_then(Value::as_array)
        .is_some_and(|ids| ids.iter().any(|v| v == id))
    {
        return Err(io::Error::other(
            "An existing Firefox policy controls this extension.",
        ));
    }
    let ops = doc
        .get_mut("policies")
        .and_then(Value::as_object_mut)
        .ok_or_else(|| io::Error::other("Invalid Firefox policies file."))?
        .entry("Extensions")
        .or_insert_with(|| json!({}));
    let dir = record_dir(&base, id);
    fs::create_dir_all(&dir)?;
    let owned = dir.join("record.json");
    let uninstalls = array(ops, "Uninstall")?;
    let our_removal = File::open(&owned)
        .ok()
        .and_then(|f| serde_json::from_reader::<_, Record>(f).ok())
        .is_some_and(|r| r.id == id && r.remove);
    if uninstalls.iter().any(|v| v == id) && !our_removal {
        return Err(io::Error::other(
            "An existing uninstall policy controls this extension.",
        ));
    }
    uninstalls.retain(|v| v != id);
    if source.is_none() {
        uninstalls.push(json!(id));
    }
    let installs = array(ops, "Install")?;
    let mut obsolete = Vec::new();
    installs.retain(|v| {
        if let Some(path) = v
            .as_str()
            .and_then(staged_path)
            .filter(|p| p.parent() == Some(&dir) && p.extension().is_some_and(|s| s == "xpi"))
        {
            obsolete.push(path.to_owned());
            false
        } else {
            true
        }
    });
    let mut staged = None;
    if let Some(src) = source {
        let mut temp = tempfile::Builder::new()
            .prefix("package-")
            .suffix(".xpi")
            .tempfile_in(&dir)?;
        io::copy(&mut File::open(src)?, &mut temp)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        let uri = url::Url::from_file_path(temp.path())
            .map_err(|_| io::Error::other("Invalid package location."))?;
        installs.push(json!(uri.as_str()));
        staged = Some(temp);
    }
    save(
        &owned,
        &Record {
            id: id.into(),
            name: name.into(),
            version: version.into(),
            remove: source.is_none(),
        },
    )?;
    if let Some(f) = staged {
        let (_, path) = f.keep()?;
        if let Err(e) = save(&policy_file, &doc) {
            let _ = fs::remove_file(path);
            return Err(e);
        }
    } else {
        save(&policy_file, &doc)?;
    }
    for old in obsolete {
        let _ = fs::remove_file(old);
    }
    Ok(())
}
#[cfg(test)]
pub fn install(
    root: &Path,
    id: &str,
    name: &str,
    version: &str,
    source: &Path,
) -> Result<(), String> {
    request(root, id, name, version, Some(source)).map_err(|e| e.to_string())
}
#[cfg(test)]
pub fn remove(root: &Path, e: &Entry) -> Result<(), String> {
    request(root, &e.id, &e.name, &e.version, None).map_err(|e| e.to_string())
}
/// Retire only requests whose result Firefox has recorded. Other policy entries remain intact.
pub fn reconcile(root: &Path) -> io::Result<()> {
    let base = directory(root);
    if !base.is_dir() {
        return Ok(());
    }
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(base.join("requests.lock"))?;
    lock.lock()?;
    let inventory = match read(&root.join("profile/extensions.json")) {
        Ok(v) => v,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    let addons = inventory["addons"]
        .as_array()
        .ok_or_else(|| io::Error::other("Invalid Firefox inventory."))?;
    let file = policy_path(root);
    let mut doc = read(&file)?;
    let Some(ops) = doc.pointer_mut("/policies/Extensions") else {
        return Ok(());
    };
    let mut finished = Vec::new();
    let mut sources = Vec::new();
    for entry in fs::read_dir(&base)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let dir = entry.path();
        let receipt = dir.join("record.json");
        let Some(rec) = File::open(&receipt)
            .ok()
            .and_then(|f| serde_json::from_reader::<_, Record>(f).ok())
        else {
            continue;
        };
        if dir != record_dir(&base, &rec.id) {
            continue;
        }
        let installed = addons
            .iter()
            .find(|v| v["location"] == "app-profile" && v["id"] == rec.id);
        if rec.remove {
            if installed.is_some() {
                continue;
            }
            let list = array(ops, "Uninstall")?;
            list.retain(|v| v != &rec.id);
        } else {
            // Firefox can assign a signed XPI an ID that was omitted from its manifest.
            let installed = installed.or_else(|| {
                if rec.id != rec.name {
                    return None;
                }
                let src = ops["Install"]
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .filter_map(staged_path)
                    .find(|p| p.parent() == Some(&dir))?;
                let expected = digest(&src)?;
                let extensions = root.join("profile").join("extensions");
                addons
                    .iter()
                    .filter(|v| v["location"] == "app-profile" && v["version"] == rec.version)
                    .find(|v| {
                        v["path"]
                            .as_str()
                            .map(Path::new)
                            .filter(|p| p.parent() == Some(&extensions))
                            .and_then(digest)
                            == Some(expected)
                    })
            });
            let Some(addon) = installed else { continue };
            if !addon["signedState"].as_i64().is_some_and(|n| n >= 2) {
                continue;
            }
            let list = array(ops, "Install")?;
            list.retain(|v| {
                if let Some(p) = v.as_str().and_then(staged_path).filter(|p| {
                    p.parent() == Some(&dir) && p.extension().is_some_and(|s| s == "xpi")
                }) {
                    sources.push(p);
                    false
                } else {
                    true
                }
            });
        }
        finished.push(receipt);
    }
    if !finished.is_empty() {
        save(&file, &doc)?;
        for path in sources {
            let _ = fs::remove_file(path);
        }
        for receipt in finished {
            fs::remove_file(&receipt)?;
            let _ = fs::remove_dir(receipt.parent().unwrap());
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn request_keeps_unrelated_policies_and_retires_after_gecko_acknowledges() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let path = policy_path(root);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let retained = "https://example.org/other.xpi";
        save(&path,&json!({"policies":{"DisableTelemetry":true,"Extensions":{"Install":[retained],"Uninstall":["other@test"],"Locked":["locked@test"]}}})).unwrap();
        let file = root.join("chosen.xpi");
        fs::write(&file, b"fixture").unwrap();
        let inventory = root.join("profile/extensions.json");
        let id = "example@test";
        install(root, id, "Example", "1.0", &file).unwrap();
        let mut rows = vec![];
        show_pending(root, &mut rows);
        assert_eq!(rows.len(), 1);
        let queued = read(&path).unwrap();
        let values = queued
            .pointer("/policies/Extensions/Install")
            .unwrap()
            .as_array()
            .unwrap();
        assert_eq!(values[0], retained);
        let staged = staged_path(values[1].as_str().unwrap()).unwrap();
        assert_eq!(fs::read(&staged).unwrap(), b"fixture");
        save(
            &inventory,
            &json!({"addons":[{"id":id,"location":"app-profile","signedState":2}]}),
        )
        .unwrap();
        reconcile(root).unwrap();
        assert!(!staged.exists());
        assert_eq!(
            read(&path).unwrap().pointer("/policies/Extensions/Install"),
            Some(&json!([retained]))
        );
        remove(root, &rows[0]).unwrap();
        save(&inventory, &json!({"addons":[]})).unwrap();
        reconcile(root).unwrap();
        let final_doc = read(&path).unwrap();
        assert_eq!(
            final_doc.pointer("/policies/Extensions/Uninstall"),
            Some(&json!(["other@test"]))
        );
        assert_eq!(
            final_doc.pointer("/policies/DisableTelemetry"),
            Some(&json!(true))
        );
        assert!(install(root, "locked@test", "Example", "1", &file).is_err());
    }
}
pub fn show_pending(root: &Path, rows: &mut Vec<Entry>) {
    let base = directory(root);
    let Ok(files) = fs::read_dir(&base) else {
        return;
    };
    let Ok(doc) = read(&policy_path(root)) else {
        return;
    };
    let ops = &doc["policies"]["Extensions"];
    for dir in files.flatten().map(|e| e.path()).filter(|p| p.is_dir()) {
        let Some(r) = File::open(dir.join("record.json"))
            .ok()
            .and_then(|f| serde_json::from_reader::<_, Record>(f).ok())
        else {
            continue;
        };
        if dir != record_dir(&base, &r.id) {
            continue;
        }
        let key = format!("gecko:{}", r.id);
        let row = rows.iter_mut().find(|e| e.key == key);
        let removal = ops["Uninstall"]
            .as_array()
            .is_some_and(|v| v.iter().any(|x| x == &r.id));
        let install = ops["Install"].as_array().is_some_and(|v| {
            v.iter()
                .filter_map(Value::as_str)
                .filter_map(staged_path)
                .any(|p| p.parent() == Some(&dir))
        });
        if let Some(row) = row {
            if removal {
                row.status = "SilentFox Firefox Edition · Removal queued".into()
            }
        } else if install && !removal {
            rows.push(Entry {
                key,
                id: r.id,
                name: r.name,
                version: r.version,
                status: "SilentFox Firefox Edition · Installation queued".into(),
                enabled: false,
            })
        }
    }
}
