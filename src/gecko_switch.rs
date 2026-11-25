use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    path::Path,
};
type Changes = BTreeMap<String, bool>;
pub fn pending(profile: &Path) -> io::Result<Changes> {
    match fs::read(profile.join("silentfox-switches.json")) {
        Ok(b) => Ok(serde_json::from_slice(&b)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Changes::new()),
        Err(e) => Err(e),
    }
}
fn atomic_json(path: &Path, value: &impl serde::Serialize) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    serde_json::to_writer(&mut file, value)?;
    file.flush()?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}
fn eligible(a: &Value) -> bool {
    a["location"] == "app-profile"
        && a["type"] == "extension"
        && a["hidden"] != true
        && a["visible"] == true
        && a["seen"] == true
        && a["appDisabled"] != true
        && a["softDisabled"] != true
        && a["embedderDisabled"] != true
        && a["pendingUninstall"] != true
        && a["blocklistState"].as_u64().unwrap_or(0) == 0
        && a["signedState"].as_i64().is_some_and(|v| v >= 2)
}
fn read_policy(profile: &Path) -> io::Result<Value> {
    let policy_path = profile
        .parent()
        .unwrap()
        .join("runtime/distribution/policies.json");
    let policies: Value = match fs::read(policy_path) {
        Ok(b) => serde_json::from_slice(&b)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Value::Null,
        Err(e) => return Err(e),
    };
    Ok(policies)
}
fn can_change(a: &Value, policies: &Value) -> bool {
    let Some(id) = a["id"].as_str() else {
        return false;
    };
    let settings = &policies["policies"]["ExtensionSettings"];
    let mode = settings
        .get(id)
        .or_else(|| settings.get("*"))
        .and_then(|s| s["installation_mode"].as_str());
    let locked = policies
        .pointer("/policies/Extensions/Locked")
        .and_then(Value::as_array)
        .is_some_and(|ids| ids.iter().any(|s| s == id));
    eligible(a) && !locked && !matches!(mode, Some("force_installed" | "blocked"))
}
fn guard(profile: &Path) -> io::Result<File> {
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(profile.join("silentfox-switches.lock"))?;
    f.lock()?;
    Ok(f)
}
// The native manager submits requests; the Firefox Edition launcher only consumes them.
#[allow(dead_code)]
pub fn request(profile: &Path, id: &str, on: bool) -> io::Result<()> {
    let _guard = guard(profile)?;
    let db: Value = serde_json::from_reader(File::open(profile.join("extensions.json"))?)?;
    let policy = read_policy(profile)?;
    let row = db["addons"]
        .as_array()
        .and_then(|rows| rows.iter().find(|a| a["id"] == id))
        .ok_or_else(|| io::Error::other("Extension is no longer installed."))?;
    if db["schemaVersion"] != 37 || !can_change(row, &policy) {
        return Err(io::Error::other(
            "This Firefox extension cannot be toggled in the current profile.",
        ));
    }
    let mut queue = pending(profile)?;
    if row["userDisabled"] == !on && row["active"] == on {
        queue.remove(id);
    } else {
        queue.insert(id.to_owned(), on);
    }
    atomic_json(&profile.join("silentfox-switches.json"), &queue)?;
    apply(profile, queue)
}
pub fn apply_pending(profile: &Path) -> io::Result<()> {
    if !profile.join("silentfox-switches.json").is_file() {
        return Ok(());
    }
    let _guard = guard(profile)?;
    apply(profile, pending(profile)?)
}
fn apply(profile: &Path, queue: Changes) -> io::Result<()> {
    if queue.is_empty() {
        return match fs::remove_file(profile.join("silentfox-switches.json")) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    // Gecko exclusively owns parent.lock throughout a live profile session on Windows.
    let _exclusive = match OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .share_mode(0)
        .open(profile.join("parent.lock"))
    {
        Ok(f) => f,
        Err(e) if matches!(e.raw_os_error(), Some(32 | 33)) => return Ok(()),
        Err(e) => return Err(e),
    };
    let path = profile.join("extensions.json");
    let mut db: Value = serde_json::from_reader(File::open(&path)?)?;
    if db["schemaVersion"] != 37 {
        return Err(io::Error::other(
            "Unknown Firefox profile format; extension settings were preserved.",
        ));
    }
    let policies = read_policy(profile)?;
    let addons = db["addons"]
        .as_array_mut()
        .ok_or_else(|| io::Error::other("Invalid Firefox extension inventory."))?;
    let mut changed = false;
    for a in addons {
        let Some(id) = a["id"].as_str() else { continue };
        let Some(&on) = queue.get(id) else { continue };
        if !can_change(a, &policies) {
            continue;
        }
        if a["userDisabled"] != !on || a["active"] != on {
            a["userDisabled"] = (!on).into();
            a["active"] = on.into();
            changed = true;
        }
    }
    if changed {
        // Discard the derived startup cache first. A failed commit rebuilds from the old database.
        match fs::remove_file(profile.join("addonStartup.json.lz4")) {
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        atomic_json(&path, &db)?;
    }
    fs::remove_file(profile.join("silentfox-switches.json"))
}
