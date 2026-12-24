use crate::{bookmarks::Bookmark, personalize::Prefs};
use native_windows_gui as nwg;
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Clone, Serialize, Deserialize)]
pub struct BackupBundle {
    pub format: String,
    pub version: String,
    pub prefs: Prefs,
    pub bookmarks: Vec<Bookmark>,
    #[serde(default)]
    pub bookmark_folders: Vec<Vec<String>>,
}

pub fn export_dialog(owner: &nwg::Window, root: &Path) -> Result<Option<String>, String> {
    let mut dialog = nwg::FileDialog::default();
    nwg::FileDialog::builder()
        .title("Export SilentFox Backup")
        .action(nwg::FileDialogAction::Save)
        .filters("SilentFox Backup (*.json)|*.json")
        .build(&mut dialog)
        .map_err(|e| e.to_string())?;
    if !dialog.run(Some(owner)) {
        return Ok(None);
    }
    let mut path = std::path::PathBuf::from(dialog.get_selected_item().map_err(|e| e.to_string())?);
    if path.extension().is_none() {
        path.set_extension("json");
    }
    let prefs = Prefs::load(root).map_err(|e| e.to_string())?;
    let lib = crate::bookmarks::library(root).unwrap_or_default();
    let count = lib.entries.len();
    let bundle = BackupBundle {
        format: "silentfox-backup-v1".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        prefs,
        bookmarks: lib.entries,
        bookmark_folders: lib.folders,
    };
    let json = serde_json::to_vec_pretty(&bundle).map_err(|e| e.to_string())?;
    fs::write(&path, json).map_err(|e| e.to_string())?;
    Ok(Some(format!(
        "Exported {count} bookmarks and all settings to {}.",
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string())
    )))
}

pub fn import_dialog(owner: &nwg::Window, root: &Path) -> Result<Option<(Prefs, usize)>, String> {
    let mut dialog = nwg::FileDialog::default();
    nwg::FileDialog::builder()
        .title("Import SilentFox Backup")
        .action(nwg::FileDialogAction::Open)
        .filters("SilentFox Backup (*.json)|*.json")
        .build(&mut dialog)
        .map_err(|e| e.to_string())?;
    if !dialog.run(Some(owner)) {
        return Ok(None);
    }
    let path = dialog.get_selected_item().map_err(|e| e.to_string())?;
    let bytes = fs::read(&path).map_err(|e| e.to_string())?;
    if bytes.len() > 32 << 20 {
        return Err("Backup file is too large (max 32 MB).".into());
    }
    let bundle: BackupBundle = serde_json::from_slice(&bytes)
        .map_err(|_| "That file is not a valid SilentFox backup.".to_owned())?;
    if bundle.format != "silentfox-backup-v1" {
        return Err("Unsupported backup format version.".into());
    }
    let bm_count = bundle.bookmarks.len();
    let restored_prefs = Prefs::update(root, |p| {
        let keep_window = p.window_state;
        *p = bundle.prefs.clone();
        if p.window_state.is_none() {
            p.window_state = keep_window;
        }
    })
    .map_err(|e| e.to_string())?;

    // Restore bookmarks atomically via the locked library writer
    let entries = bundle.bookmarks;
    let folders = bundle.bookmark_folders;
    crate::bookmarks::edit_library(root, |lib| {
        lib.entries = entries;
        lib.folders = folders;
        Ok(())
    })
    .map_err(|e| e.to_string())?;
    Ok(Some((restored_prefs, bm_count)))
}

pub fn pick_downloads_folder(owner: &nwg::Window) -> Result<Option<String>, String> {
    let mut dialog = nwg::FileDialog::default();
    nwg::FileDialog::builder()
        .title("Select Downloads Folder")
        .action(nwg::FileDialogAction::OpenDirectory)
        .build(&mut dialog)
        .map_err(|e| e.to_string())?;
    if !dialog.run(Some(owner)) {
        return Ok(None);
    }
    let item = dialog.get_selected_item().map_err(|e| e.to_string())?;
    Ok(Some(item.to_string_lossy().into_owned()))
}
