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

#[derive(Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub folders: Vec<String>,
}
impl Bookmark {
    pub fn from_url(u: &Url) -> Self {
        Self {
            url: u.to_string(),
            title: u.host_str().unwrap_or(u.as_str()).to_owned(),
            folders: Vec::new(),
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
    let path = folder.join("cove-bookmarks.json");
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    if file.metadata()?.len() > 16 << 20 {
        return Err(io::Error::other("Bookmark file exceeds 16 MiB."));
    }
    let values: Vec<serde_json::Value> = serde_json::from_reader(file)?;
    values
        .into_iter()
        .map(|v| {
            let mut b = if let Some(s) = v.as_str() {
                Bookmark::from_url(&cove_native::destination(s, None).map_err(io::Error::other)?)
            } else {
                serde_json::from_value(v)?
            };
            b.url = cove_native::destination(&b.url, None)
                .map_err(io::Error::other)?
                .to_string();
            Ok(b)
        })
        .collect()
}
fn modify(folder: &Path, edit: impl FnOnce(&mut Vec<Bookmark>)) -> io::Result<Vec<Bookmark>> {
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(folder.join("cove-bookmarks.lock"))?;
    lock.lock()?;
    let mut values = read(folder)?;
    edit(&mut values);
    let bytes = serde_json::to_vec_pretty(&values)?;
    if bytes.len() > 16 << 20 {
        return Err(io::Error::other("Bookmark file exceeds 16 MiB."));
    }
    let tmp = folder.join(format!("cove-bookmarks-{}.tmp", std::process::id()));
    fs::write(&tmp, bytes)?;
    fs::rename(tmp, folder.join("cove-bookmarks.json"))?;
    Ok(values)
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
    if u.scheme() != "https" || !u.username().is_empty() || u.password().is_some() {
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
    })
}
fn from_html(source: &Path) -> io::Result<Vec<Bookmark>> {
    if source.metadata()?.len() > 32 << 20 {
        return Err(io::Error::other("Export exceeds 32 MiB."));
    }
    let html = fs::read_to_string(source)?;
    let doc = scraper::Html::parse_document(&html);
    let mut rows = vec![];
    let mut path = vec![];
    let mut pending = None;
    let mut levels = vec![];
    for edge in doc.tree.root().traverse() {
        match edge {
            ego_tree::iter::Edge::Open(n) => {
                if let Some(e) = scraper::ElementRef::wrap(n) {
                    match e.value().name() {
                        "h3" => pending = Some(e.text().collect::<String>()),
                        "dl" => {
                            levels.push(path.len());
                            if let Some(folder) = pending.take() {
                                path.push(folder);
                            }
                        }
                        "a" => {
                            pending = None;
                            if let Some(b) = e
                                .attr("href")
                                .and_then(|u| entry(u, &e.text().collect::<String>(), &path))
                            {
                                rows.push(b);
                            }
                        }
                        _ => {}
                    }
                }
            }
            ego_tree::iter::Edge::Close(n) => {
                if n.value().as_element().is_some_and(|e| e.name() == "dl") {
                    path.truncate(levels.pop().unwrap_or(0));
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
    fn merge_html_and_firefox_database_keeps_titles_and_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(
            root.join("cove-bookmarks.json"),
            r#"["https://existing.example/"]"#,
        )
        .unwrap();
        let html = root.join("bookmarks.html");
        fs::write(&html,r#"<DL><p><DT><H3>Projects</H3><DL><p><DT><A HREF="https://cove.example/">Cove &amp; tools</A></DL><p></DL>"#).unwrap();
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
        assert_eq!(all[1].title, "Cove & tools");
        assert_eq!(all[1].folders, ["Projects"]);
        assert_eq!(all[2].title, "From Firefox");
        assert_eq!(all[2].folders, ["Toolbar"]);
        assert_eq!(fs::read(db_path).unwrap(), snapshot);
    }
}
