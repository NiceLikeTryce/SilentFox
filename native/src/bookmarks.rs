use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io,
    path::Path,
};
use url::Url;

pub fn firefox_profiles() -> Vec<(String, String)> {
    let Some(root) = std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .map(|d| d.join("Mozilla/Firefox"))
    else {
        return vec![];
    };
    let mut profiles = Vec::new();
    if let Ok(ini) = fs::read_to_string(root.join("profiles.ini")) {
        for section in ini.split('[').filter(|s| s.starts_with("Profile")) {
            let get = |key: &str| {
                section
                    .lines()
                    .filter_map(|s| s.split_once('='))
                    .find(|(k, _)| *k == key)
                    .map(|(_, v)| v.trim())
            };
            if let Some(path) = get("Path") {
                let p = if get("IsRelative") == Some("0") {
                    std::path::PathBuf::from(path)
                } else {
                    root.join(path)
                }
                .join("places.sqlite");
                if p.is_file() {
                    profiles.push((
                        format!("Firefox profile   ·   {}", get("Name").unwrap_or(path)),
                        p.to_string_lossy().into_owned(),
                    ));
                }
            }
        }
    }
    profiles
}
pub fn chrome_profiles() -> Vec<(String, String)> {
    let Some(root) = std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .map(|root| root.join("Google/Chrome/User Data"))
    else {
        return vec![];
    };
    let Ok(dirs) = fs::read_dir(root) else {
        return vec![];
    };
    let mut profiles: Vec<_> = dirs
        .flatten()
        .filter_map(|dir| {
            let path = dir.path().join("Bookmarks");
            path.is_file().then(|| {
                (
                    format!("Chrome profile   ·   {}", dir.file_name().to_string_lossy()),
                    path.to_string_lossy().into_owned(),
                )
            })
        })
        .collect();
    profiles.sort();
    profiles
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
}
impl Bookmark {
    pub fn from_url(u: &Url) -> Self {
        Self {
            url: u.to_string(),
            title: u.host_str().unwrap_or(u.as_str()).to_owned(),
            folders: Vec::new(),
            tags: Vec::new(),
        }
    }
    pub fn with_page_title(mut self, title: &str) -> Self {
        let title: String = title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .filter(|c| !c.is_control())
            .take(256)
            .collect();
        if !title.is_empty() && title != self.url {
            self.title = title;
        }
        self
    }
    pub fn on_toolbar(&self) -> bool {
        self.folders.is_empty()
            || matches!(self.folders.as_slice(), [folder] if toolbar_root(folder))
    }
    pub fn toolbar_folder(&self) -> Option<&str> {
        let [root, folder, ..] = self.folders.as_slice() else {
            return None;
        };
        toolbar_root(root).then_some(folder)
    }
}
fn toolbar_root(name: &str) -> bool {
    matches!(name, "Bookmarks Toolbar" | "Bookmarks Bar" | "Toolbar")
}
pub fn read(folder: &Path) -> io::Result<Vec<Bookmark>> {
    Ok(library(folder)?.entries)
}

pub const ROOTS: [&str; 4] = [
    "Bookmarks Toolbar",
    "Bookmarks Menu",
    "Other Bookmarks",
    "Mobile Bookmarks",
];
pub type Folder = Vec<String>;

pub fn folder_path(path: &[String]) -> Folder {
    let mut path: Folder = path
        .iter()
        .filter(|part| !part.is_empty())
        .cloned()
        .collect();
    if path.is_empty() {
        path.push(ROOTS[0].to_owned());
    } else if toolbar_root(&path[0]) {
        path[0] = ROOTS[0].to_owned();
    }
    path
}

#[derive(Default)]
pub struct Library {
    pub entries: Vec<Bookmark>,
    pub folders: Vec<Folder>,
}

impl Library {
    pub fn move_to_toolbar(&mut self, marks: &[Bookmark], before: Option<&Url>) -> io::Result<()> {
        let mut selected = HashSet::new();
        let mut urls = HashSet::new();
        for mark in marks {
            let index = self
                .entries
                .iter()
                .position(|entry| entry == mark)
                .ok_or_else(|| {
                    io::Error::other(
                        "The bookmark selection has changed. Reopen the Library and try again.",
                    )
                })?;
            if !urls.insert(mark.url.as_str()) {
                return Err(io::Error::other(
                    "Select one bookmark per address to move to the toolbar.",
                ));
            }
            selected.insert(index);
        }
        if self.entries.iter().enumerate().any(|(index, mark)| {
            mark.on_toolbar() && !selected.contains(&index) && urls.contains(mark.url.as_str())
        }) {
            return Err(io::Error::other(
                "A bookmark with this address already exists on the toolbar.",
            ));
        }
        // If the drop lands on a selected bookmark, use the next surviving
        // toolbar item as the anchor. Matching only toolbar entries avoids
        // placing the selection next to an identically named link in a folder.
        let anchor = before.and_then(|url| {
            self.entries
                .iter()
                .position(|mark| mark.on_toolbar() && mark.url == url.as_str())
        });
        let mut entries = Vec::with_capacity(self.entries.len());
        let mut insert_at = None;
        for (index, mark) in std::mem::take(&mut self.entries).into_iter().enumerate() {
            if selected.contains(&index) {
                let source = folder_path(&mark.folders);
                if source.len() > 1 && !self.folders.contains(&source) {
                    self.folders.push(source);
                }
            } else {
                if insert_at.is_none() && mark.on_toolbar() && anchor.is_some_and(|at| index >= at)
                {
                    insert_at = Some(entries.len());
                }
                entries.push(mark);
            }
        }
        let index = insert_at.unwrap_or(entries.len());
        entries.splice(
            index..index,
            marks.iter().cloned().map(|mark| Bookmark {
                folders: Vec::new(),
                ..mark
            }),
        );
        self.entries = entries;
        Ok(())
    }

    pub fn paths(&self) -> Vec<Folder> {
        let mut paths: Vec<_> = ROOTS.into_iter().map(|name| vec![name.into()]).collect();
        for path in self
            .folders
            .iter()
            .cloned()
            .chain(self.entries.iter().map(|mark| folder_path(&mark.folders)))
        {
            for depth in 1..=path.len() {
                if !paths.iter().any(|item| item == &path[..depth]) {
                    paths.push(path[..depth].to_vec());
                }
            }
        }
        paths
    }

    pub fn move_items(
        &mut self,
        marks: &[Bookmark],
        folders: &[Folder],
        target: &Folder,
    ) -> io::Result<()> {
        if target.is_empty() || !self.paths().contains(target) {
            return Err(io::Error::other("Choose a destination folder."));
        }
        let mut paths = Vec::new();
        for source in folders {
            if source.len() < 2 || target.starts_with(source) {
                return Err(io::Error::other("Choose a folder outside the selection."));
            }
            if &source[..source.len() - 1] == target.as_slice() {
                continue;
            }
            let mut destination = target.clone();
            destination.push(source.last().unwrap().clone());
            paths.push((source.clone(), destination));
        }
        self.relocate(marks, target, &paths)
    }

    pub fn rename_folder(&mut self, path: &Folder, name: String) -> io::Result<()> {
        if path.len() < 2 || !self.paths().contains(path) {
            return Err(io::Error::other("Choose a bookmark folder."));
        }
        if path.last() == Some(&name) {
            return Ok(());
        }
        let mut target = path.clone();
        *target.last_mut().unwrap() = name;
        self.relocate(&[], &Vec::new(), &[(path.clone(), target)])
    }

    fn relocate(
        &mut self,
        marks: &[Bookmark],
        target: &Folder,
        paths: &[(Folder, Folder)],
    ) -> io::Result<()> {
        let existing = self.paths();
        let mut targets = HashSet::new();
        for (_, to) in paths {
            if existing.contains(to) || !targets.insert(to) {
                return Err(io::Error::other(
                    "That folder name already exists at the destination.",
                ));
            }
        }
        let remap = |path: &Folder| {
            paths.iter().find_map(|(from, to)| {
                path.strip_prefix(from.as_slice())
                    .map(|suffix| [to.as_slice(), suffix].concat())
            })
        };
        let mut entries = self.entries.clone();
        let mut occupied = HashSet::new();
        for entry in &self.entries {
            let path = folder_path(&entry.folders);
            if !marks.contains(entry) && remap(&path).is_none() {
                occupied.insert((entry.url.clone(), path));
            }
        }
        for entry in &mut entries {
            let path = folder_path(&entry.folders);
            let destination = if marks.contains(entry) {
                Some(target.clone())
            } else {
                remap(&path)
            };
            if let Some(destination) = destination {
                if !occupied.insert((entry.url.clone(), destination.clone())) {
                    return Err(io::Error::other(
                        "A bookmark with this address already exists in the destination folder.",
                    ));
                }
                entry.folders = destination;
            }
        }
        self.entries = entries;
        for folder in &mut self.folders {
            if let Some(destination) = remap(folder) {
                *folder = destination;
            }
        }
        for (_, to) in paths {
            if !self.folders.contains(to) {
                self.folders.push(to.clone());
            }
        }
        Ok(())
    }
}

pub fn library(folder: &Path) -> io::Result<Library> {
    read_library(&folder.join("silentfox-bookmarks.json"))
}

pub fn read_library(path: &Path) -> io::Result<Library> {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Library::default()),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() > 16 << 20 {
        return Err(io::Error::other("Bookmark file exceeds 16 MiB."));
    }
    let values: Vec<serde_json::Value> = serde_json::from_reader(file)?;
    let mut library = Library::default();
    for v in values {
        if let Some(path) = v.get("folder") {
            let path: Folder = serde_json::from_value(path.clone())?;
            if !path.is_empty() && path.len() <= 64 {
                library.folders.push(folder_path(&path));
            }
        } else {
            let mut b = if let Some(s) = v.as_str() {
                Bookmark::from_url(&silentfox::web_destination(s, None).map_err(io::Error::other)?)
            } else {
                serde_json::from_value(v)?
            };
            b.url = silentfox::web_destination(&b.url, None)
                .map_err(io::Error::other)?
                .to_string();
            library.entries.push(b);
        }
    }
    Ok(library)
}
fn modify(folder: &Path, edit: impl FnOnce(&mut Vec<Bookmark>)) -> io::Result<Vec<Bookmark>> {
    Ok(edit_library(folder, |library| {
        edit(&mut library.entries);
        Ok(())
    })?
    .entries)
}

pub fn edit_library(
    folder: &Path,
    edit: impl FnOnce(&mut Library) -> io::Result<()>,
) -> io::Result<Library> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("silentfox-bookmarks.lock"))?;
    lock.lock()?;
    let mut values = library(folder)?;
    edit(&mut values)?;
    let bytes = backup(&values)?;
    if bytes.len() > 16 << 20 {
        return Err(io::Error::other("Bookmark file exceeds 16 MiB."));
    }
    let tmp = folder.join(format!("silentfox-bookmarks-{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, folder.join("silentfox-bookmarks.json"))?;
    Ok(values)
}

pub fn backup(library: &Library) -> io::Result<Vec<u8>> {
    let mut values = serde_json::to_value(&library.entries)?
        .as_array()
        .unwrap()
        .clone();
    values.extend(
        library
            .folders
            .iter()
            .map(|folder| serde_json::json!({"folder":folder})),
    );
    Ok(serde_json::to_vec_pretty(&values)?)
}

pub fn html(library: &Library) -> String {
    fn escape(s: &str) -> String {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }
    fn write_folder(out: &mut String, library: &Library, paths: &[Folder], folder: &[String]) {
        use std::fmt::Write;
        for path in paths
            .iter()
            .filter(|path| path.len() == folder.len() + 1 && path.starts_with(folder))
        {
            let toolbar = if path.as_slice() == [ROOTS[0]] {
                " PERSONAL_TOOLBAR_FOLDER=\"true\""
            } else {
                ""
            };
            let _ = writeln!(
                out,
                "<DT><H3{toolbar}>{}</H3>\n<DL><p>",
                escape(path.last().unwrap())
            );
            write_folder(out, library, paths, path);
            out.push_str("</DL><p>\n");
        }
        for entry in library
            .entries
            .iter()
            .filter(|entry| folder_path(&entry.folders) == folder)
        {
            let _ = writeln!(
                out,
                "<DT><A HREF=\"{}\" TAGS=\"{}\">{}</A>",
                escape(&entry.url),
                escape(&entry.tags.join(",")),
                escape(&entry.title)
            );
        }
    }
    let mut out = String::from("<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n<TITLE>Bookmarks</TITLE>\n<H1>Bookmarks</H1>\n<DL><p>\n");
    write_folder(&mut out, library, &library.paths(), &[]);
    out.push_str("</DL><p>\n");
    out
}
pub fn change(
    folder: &Path,
    old: Option<&Bookmark>,
    new: Option<Bookmark>,
) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        let original = old.and_then(|old| {
            items
                .iter()
                .position(|item| item.url == old.url && item.folders == old.folders)
        });
        if let Some(index) = original {
            items.remove(index);
        }
        if let Some(new) = new {
            if let Some(item) = items
                .iter_mut()
                .find(|item| item.url == new.url && item.folders == new.folders)
            {
                *item = new;
            } else {
                items.insert(original.unwrap_or(items.len()), new);
            }
        }
    })
}
pub fn rename_toolbar_folder(
    folder: &Path,
    old_name: &str,
    new_name: &str,
) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        for item in items.iter_mut() {
            if item.toolbar_folder() == Some(old_name) && item.folders.len() >= 2 {
                item.folders[1] = new_name.to_string();
            }
        }
    })
}
pub fn delete_toolbar_folder(folder: &Path, name: &str) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        items.retain(|item| item.toolbar_folder() != Some(name));
    })
}
pub fn sort_toolbar_folder(folder: &Path, name: &str) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        let positions: Vec<usize> = items
            .iter()
            .enumerate()
            .filter_map(|(i, item)| (item.toolbar_folder() == Some(name)).then_some(i))
            .collect();
        let mut sorted: Vec<Bookmark> = positions.iter().map(|&i| items[i].clone()).collect();
        sorted.sort_by(|a, b| {
            a.title
                .to_lowercase()
                .cmp(&b.title.to_lowercase())
                .then_with(|| a.url.cmp(&b.url))
        });
        for (slot, item) in positions.into_iter().zip(sorted) {
            items[slot] = item;
        }
    })
}
pub fn update_default_title(
    folder: &Path,
    pending: &Bookmark,
    title: &str,
) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        if let Some(item) = items.iter_mut().find(|item| {
            item.url == pending.url
                && item.folders == pending.folders
                && item.title == pending.title
        }) {
            *item = pending.clone().with_page_title(title);
        }
    })
}
pub fn insert(
    folder: &Path,
    bookmark: Bookmark,
    before: Option<&Url>,
) -> io::Result<Vec<Bookmark>> {
    modify(folder, |items| {
        if before.is_some_and(|url| url.as_str() == bookmark.url) {
            return;
        }
        let bookmark = items
            .iter()
            .position(|item| item.url == bookmark.url && item.on_toolbar())
            .map(|index| items.remove(index))
            .unwrap_or(bookmark);
        let bookmark = Bookmark {
            folders: vec![],
            ..bookmark
        };
        let index = before
            .and_then(|anchor| items.iter().position(|item| item.url == anchor.as_str()))
            .unwrap_or(items.len());
        items.insert(index, bookmark);
    })
}
fn from_chrome(source: &Path) -> io::Result<Vec<Bookmark>> {
    fn append(node: &serde_json::Value, folders: &mut Vec<String>, out: &mut Vec<Bookmark>) {
        match node["type"].as_str() {
            Some("url") => {
                if let Some(url) = node["url"].as_str() {
                    if let Some(bookmark) = entry(url, node["name"].as_str().unwrap_or(""), folders)
                    {
                        out.push(bookmark);
                    }
                }
            }
            Some("folder") if folders.len() < 64 => {
                let Some(children) = node["children"].as_array() else {
                    return;
                };
                folders.push(
                    node["name"]
                        .as_str()
                        .unwrap_or("Folder")
                        .chars()
                        .take(256)
                        .collect(),
                );
                for child in children {
                    append(child, folders, out);
                }
                folders.pop();
            }
            _ => {}
        }
    }
    let source = fs::File::open(source)?;
    if source.metadata()?.len() > 32 << 20 {
        return Err(io::Error::other("Chrome bookmarks file exceeds 32 MiB."));
    }
    let data: serde_json::Value = serde_json::from_reader(source)?;
    let roots = data["roots"]
        .as_object()
        .ok_or_else(|| io::Error::other("This file does not contain Chrome bookmarks."))?;
    let mut out = Vec::new();
    for (key, folder) in [
        ("bookmark_bar", None),
        ("other", Some("Other Bookmarks")),
        ("synced", Some("Mobile Bookmarks")),
    ] {
        if let Some(children) = roots.get(key).and_then(|root| root["children"].as_array()) {
            let mut folders = folder.into_iter().map(str::to_owned).collect();
            for child in children {
                append(child, &mut folders, &mut out);
            }
        }
    }
    Ok(out)
}
fn entry(href: &str, title: &str, folders: &[String]) -> Option<Bookmark> {
    let u = Url::parse(href).ok()?;
    if crate::url_drop::parse(u.as_str()).is_none() {
        return None;
    }
    Some(Bookmark {
        url: u.to_string(),
        title: if title.trim().is_empty() {
            u.host_str()?.into()
        } else {
            title.trim().chars().take(256).collect()
        },
        folders: folders.to_vec(),
        tags: Vec::new(),
    })
}
fn from_html(source: &Path) -> io::Result<Vec<Bookmark>> {
    if source.metadata()?.len() > 32 << 20 {
        return Err(io::Error::other("Export exceeds 32 MiB."));
    }
    let html = fs::read_to_string(source)?;
    let mut rows = vec![];
    let mut path = vec![];
    let mut pending = None;
    let mut levels = vec![];
    for tok in silentfox::html_scan::scan_netscape_bookmarks(&html) {
        match tok {
            silentfox::html_scan::BookmarkToken::FolderHeading(name) => pending = Some(name),
            silentfox::html_scan::BookmarkToken::ListOpen => {
                levels.push(path.len());
                if let Some(folder) = pending.take() {
                    path.push(folder);
                }
            }
            silentfox::html_scan::BookmarkToken::ListClose => {
                path.truncate(levels.pop().unwrap_or(0));
            }
            silentfox::html_scan::BookmarkToken::Link { href, tags, title } => {
                pending = None;
                if let Some(mut b) = entry(&href, &title, &path) {
                    b.tags = tags
                        .split(',')
                        .map(str::trim)
                        .filter(|tag| !tag.is_empty())
                        .map(str::to_owned)
                        .collect();
                    rows.push(b);
                }
            }
        }
    }
    Ok(rows)
}
fn from_places(source: &Path) -> io::Result<Vec<Bookmark>> {
    let db =
        rusqlite::Connection::open_with_flags(source, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(io::Error::other)?;
    let mut stmt=db.prepare("WITH RECURSIVE tree(id,type,fk,title,folders,depth,ord) AS (
    SELECT id,type,fk,title,json_array(),0,'' FROM moz_bookmarks WHERE parent=0
    UNION ALL SELECT b.id,b.type,b.fk,b.title,CASE WHEN t.depth>0 THEN json_insert(t.folders,'$[#]',coalesce(t.title,'')) ELSE t.folders END,t.depth+1,t.ord||printf('/%08d',b.position)
    FROM tree t JOIN moz_bookmarks b ON b.parent=t.id WHERE t.type=2 AND t.depth<64 AND b.guid<>'tags________')
    SELECT p.url,coalesce(t.title,p.title,''),t.folders FROM tree t JOIN moz_places p ON p.id=t.fk WHERE t.type=1 ORDER BY t.ord").map_err(io::Error::other)?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(io::Error::other)?;
    let mut out = vec![];
    for row in rows {
        let (u, t, f) = row.map_err(io::Error::other)?;
        if let Some(b) = entry(&u, &t, &serde_json::from_str::<Vec<String>>(&f)?) {
            out.push(b);
        }
    }
    Ok(out)
}
pub fn import(folder: &Path, source: &Path) -> io::Result<(Vec<Bookmark>, usize)> {
    let items = if source
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("sqlite"))
    {
        from_places(source)?
    } else if source
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("Bookmarks"))
        || source
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
    {
        from_chrome(source)?
    } else {
        from_html(source)?
    };
    let mut added = 0;
    let values = modify(folder, |values| {
        let mut seen: HashSet<_> = values
            .iter()
            .map(|b| (&b.url, &b.folders))
            .map(|(u, f)| (u.clone(), f.clone()))
            .collect();
        for b in items {
            if seen.insert((b.url.clone(), b.folders.clone())) {
                values.push(b);
                added += 1;
            }
        }
    })?;
    Ok((values, added))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_bookmarks_to_toolbar_keeps_order_tags_and_empty_source_folder() {
        let folder = vec![ROOTS[2].into(), "Reading".into()];
        let bookmark = |suffix| {
            Bookmark::from_url(&Url::parse(&format!("https://example.com/{suffix}")).unwrap())
        };
        let anchor = bookmark("first");
        let mut moved = bookmark("moved");
        moved.title = "Keep my title".into();
        moved.folders = folder.clone();
        moved.tags = vec!["reading".into()];
        let other = bookmark("last");
        let mut library = Library {
            entries: vec![anchor.clone(), moved.clone(), other.clone()],
            folders: Vec::new(),
        };
        library
            .move_to_toolbar(
                std::slice::from_ref(&moved),
                Some(&Url::parse(&anchor.url).unwrap()),
            )
            .unwrap();
        assert_eq!(
            library
                .entries
                .iter()
                .map(|entry| entry.url.as_str())
                .collect::<Vec<_>>(),
            [&moved.url, &anchor.url, &other.url]
        );
        assert!(library.entries[0].on_toolbar());
        assert_eq!(library.entries[0].tags, moved.tags);
        assert_eq!(library.entries[0].title, moved.title);
        assert!(library.folders.contains(&folder));
        library.entries.push(moved.clone());
        assert!(library.move_to_toolbar(&[moved], None).is_err());
        assert_eq!(library.entries.len(), 4);
    }

    #[test]
    fn library_keeps_empty_folders_and_moves_nested_bookmarks_safely() {
        let directory = tempfile::tempdir().unwrap();
        let source = vec![ROOTS[0].into(), "Samples".to_owned()];
        let child = [source.as_slice(), &["Nested".to_owned()]].concat();
        let target = vec![ROOTS[2].into()];
        let url = Url::parse("https://example.com/").unwrap();
        edit_library(directory.path(), |lib| {
            lib.folders.push(child.clone());
            let mut mark = Bookmark::from_url(&url);
            mark.folders = child.clone();
            mark.tags.push("test".into());
            lib.entries.push(mark);
            Ok(())
        })
        .unwrap();
        let mut moved = edit_library(directory.path(), |lib| {
            lib.move_items(&[], &[source], &target)
        })
        .unwrap();
        assert_eq!(
            moved.entries[0].folders,
            vec![ROOTS[2], "Samples", "Nested"]
        );
        assert_eq!(moved.entries[0].tags, ["test"]);
        let source = moved.entries[0].folders.clone();
        assert!(moved
            .move_items(&[], std::slice::from_ref(&source), &source)
            .is_err());
        assert!(
            read_library(&directory.path().join("silentfox-bookmarks.json"))
                .unwrap()
                .folders
                .contains(&source)
        );
        let html_path = directory.path().join("export.html");
        fs::write(&html_path, html(&moved)).unwrap();
        let from_export = from_html(&html_path).unwrap();
        assert_eq!(from_export[0].tags, ["test"]);
        assert_eq!(from_export[0].folders, source);
    }

    #[test]
    fn merge_html_and_firefox_database_keeps_titles_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("silentfox-bookmarks.json"),
            r#"["https://existing.example/"]"#,
        )
        .unwrap();
        let html = root.join("bookmarks.html");
        fs::write(&html,r#"<DL><p><DT><H3>Projects</H3><DL><p><DT><A HREF="https://silentfox.example/">SilentFox &amp; tools</A></DL><p></DL>"#).unwrap();
        let (_, count) = import(root, &html).unwrap();
        assert_eq!(count, 1);
        assert_eq!(import(root, &html).unwrap().1, 0);
        let db_path = root.join("places.sqlite");
        let db = rusqlite::Connection::open(&db_path).unwrap();
        db.execute_batch("CREATE TABLE moz_bookmarks(id INTEGER PRIMARY KEY,parent INTEGER,type INTEGER,fk INTEGER,title TEXT,position INTEGER,guid TEXT); CREATE TABLE moz_places(id INTEGER PRIMARY KEY,url TEXT,title TEXT); INSERT INTO moz_bookmarks VALUES(1,0,2,NULL,'',0,'root________'),(2,1,2,NULL,'Toolbar',0,'toolbar_____'),(3,2,1,4,'From Firefox',0,'123456789012'),(5,1,2,NULL,'Tags',1,'tags________'),(6,5,1,4,'Tag copy',0,'abc456789012'); INSERT INTO moz_places VALUES(4,'https://sqlite.example/','Page title');").unwrap();
        drop(db);
        let snapshot = fs::read(&db_path).unwrap();
        let (all, added) = import(root, &db_path).unwrap();
        assert_eq!(added, 1);
        assert_eq!(all.len(), 3);
        assert_eq!(all[1].title, "SilentFox & tools");
        assert_eq!(all[1].folders, ["Projects"]);
        assert_eq!(all[2].title, "From Firefox");
        assert_eq!(all[2].folders, ["Toolbar"]);
        assert_eq!(fs::read(db_path).unwrap(), snapshot);
    }
}
