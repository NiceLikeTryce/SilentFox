use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{cell::Cell, fs::File, io::Read, path::Path};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Palette {
    pub frame: u32,
    pub inactive: u32,
    pub toolbar: u32,
    pub field: u32,
    pub ink: u32,
    pub field_ink: u32,
    pub accent: u32,
    pub selected: u32,
    pub selected_ink: u32,
    pub tab_ink: u32,
    pub panel: u32,
    pub panel_ink: u32,
}

pub const COVE: Palette = Palette {
    frame: 0,
    inactive: 0,
    toolbar: 0x00121110,
    field: 0x00232220,
    ink: 0x00fac03c,
    field_ink: 0x00fac03c,
    accent: 0x00fac03c,
    selected: 0x00151210,
    selected_ink: 0x00fac03c,
    tab_ink: 0x00fac03c,
    panel: 0x001a1715,
    panel_ink: 0x00f4efeb,
};
pub const DARK: Palette = Palette {
    frame: 0x00202021,
    inactive: 0x0027292b,
    toolbar: 0x002c2b2b,
    field: 0x001b1b1b,
    ink: 0x00eeeeee,
    field_ink: 0x00eeeeee,
    accent: 0x00ffbc81,
    selected: 0x00424140,
    selected_ink: 0x00ffffff,
    tab_ink: 0x00dddddd,
    panel: 0x00282625,
    panel_ink: 0x00eeeeee,
};
pub const LIGHT: Palette = Palette {
    frame: 0x00e6e3df,
    inactive: 0x00eceae8,
    toolbar: 0x00faf8f6,
    field: 0x00efede9,
    ink: 0x003a2d21,
    field_ink: 0x003a2d21,
    accent: 0x00884d18,
    selected: 0x00ffffff,
    selected_ink: 0x003a2d21,
    tab_ink: 0x00534639,
    panel: 0x00f6f4f2,
    panel_ink: 0x003a2d21,
};
impl Default for Palette {
    fn default() -> Self {
        COVE
    }
}
thread_local! {
    static PALETTE: Cell<Palette> = const { Cell::new(COVE) };
}
pub fn apply(palette: Palette) {
    PALETTE.set(palette);
}
pub fn current() -> Palette {
    PALETTE.get()
}

pub fn mix(a: u32, b: u32, percent: u32) -> u32 {
    let channel = |shift: u32| {
        (((a >> shift) & 255) * (100 - percent) + ((b >> shift) & 255) * percent) / 100
    };
    channel(0) | (channel(8) << 8) | (channel(16) << 16)
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Imported {
    pub name: String,
    pub palette: Palette,
}

fn color(value: &Value, base: u32) -> Option<u32> {
    let hex;
    let channels = if let Some(text) = value.as_str() {
        let text = text.trim();
        if let Some(string) = text.strip_prefix('#') {
            hex = match string.len() {
                3 | 4 => string.chars().flat_map(|c| [c, c]).collect::<String>(),
                6 | 8 => string.to_string(),
                _ => return None,
            };
            let n = u32::from_str_radix(&hex, 16).ok()?;
            let (n, alpha) = if hex.len() == 8 {
                (n >> 8, n & 255)
            } else {
                (n, 255)
            };
            let bgr = n.swap_bytes() >> 8;
            return Some(mix(base, bgr, (alpha * 100 + 127) / 255));
        }
        text.strip_prefix("rgb(")
            .or_else(|| text.strip_prefix("rgba("))?
            .strip_suffix(')')?
            .split(',')
            .map(|part| part.trim().parse().ok())
            .collect::<Option<Vec<f64>>>()?
    } else {
        value
            .as_array()?
            .iter()
            .map(Value::as_f64)
            .collect::<Option<Vec<_>>>()?
    };
    let [red, green, blue, alpha @ ..] = channels.as_slice() else {
        return None;
    };
    if alpha.len() > 1 || channels.iter().any(|c| !c.is_finite()) {
        return None;
    }
    let byte = |c: f64| c.round().clamp(0., 255.) as u32;
    let rgb = byte(*red) | (byte(*green) << 8) | (byte(*blue) << 16);
    let percent = (alpha.first().copied().unwrap_or(1.).clamp(0., 1.) * 100.).round() as u32;
    Some(mix(base, rgb, percent))
}

pub fn import(path: &Path) -> Result<Imported, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() > 32 << 20 {
        return Err("The theme exceeds 32 MiB.".into());
    }
    let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    archive
        .by_name("manifest.json")
        .map_err(|_| "The theme has no manifest.")?
        .take((128 << 10) + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > 128 << 10 {
        return Err("The theme manifest is too large.".into());
    }
    let manifest: Value = serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
    let colors = manifest["theme"]["colors"]
        .as_object()
        .ok_or("Choose a Firefox static theme with colors.")?;
    let get = |key: &str, default| {
        colors
            .get(key)
            .and_then(|v| color(v, default))
            .unwrap_or(default)
    };
    let frame = get("frame", COVE.frame);
    let toolbar = get("toolbar", COVE.toolbar);
    let field = get("toolbar_field", COVE.field);
    let ink = get("toolbar_text", get("bookmark_text", COVE.ink));
    let tab_ink = get("tab_background_text", ink);
    let selected = get("tab_selected", toolbar);
    let panel = get("ntp_background", COVE.panel);
    let palette = Palette {
        frame,
        inactive: get("frame_inactive", frame),
        toolbar,
        field,
        ink,
        field_ink: get("toolbar_field_text", ink),
        accent: get("icons", ink),
        selected,
        selected_ink: get("tab_text", tab_ink),
        tab_ink,
        panel,
        panel_ink: get("ntp_text", COVE.panel_ink),
    };
    let name = manifest["name"]
        .as_str()
        .filter(|name| !name.starts_with("__MSG_"))
        .unwrap_or("Imported Firefox theme");
    Ok(Imported {
        name: name.chars().filter(|c| !c.is_control()).take(70).collect(),
        palette,
    })
}

#[cfg(test)]
#[test]
fn firefox_theme_colors_use_the_native_palette_and_keep_default_fallbacks() {
    use std::io::Write;
    let archive = tempfile::NamedTempFile::new().unwrap();
    let mut zip = zip::ZipWriter::new(archive.reopen().unwrap());
    zip.start_file("manifest.json", zip::write::SimpleFileOptions::default())
        .unwrap();
    zip.write_all(
        br##"{"name":"Test theme","theme":{"colors":{
        "frame":"#123456","toolbar":[64,32,16],"toolbar_field":"rgba(255, 0, 0, 0.5)",
        "toolbar_text":"#fff","tab_selected":"#ff0","icons":"#0f0"
    }}}"##,
    )
    .unwrap();
    zip.finish().unwrap();
    let imported = import(archive.path()).unwrap();
    assert_eq!(imported.name, "Test theme");
    assert_eq!(imported.palette.frame, 0x563412);
    assert_eq!(imported.palette.inactive, imported.palette.frame);
    assert_eq!(imported.palette.toolbar, 0x102040);
    assert_eq!(imported.palette.field, mix(COVE.field, 0x0000ff, 50));
    assert_eq!(imported.palette.ink, 0xffffff);
    assert_eq!(imported.palette.accent, 0x00ff00);
    assert_eq!(imported.palette.panel, COVE.panel);
}
