use crate::theme_artwork::{self, Artwork};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cell::{Cell, RefCell},
    fs::{self, File},
    io::{Read, Write},
    path::Path,
    time::Instant,
};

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

pub const SILENTFOX: Palette = Palette {
    frame: 0x00131110,
    inactive: 0x00181615,
    toolbar: 0x001B1918,
    field: 0x00262422,
    ink: 0x00ECEAE8,
    field_ink: 0x00F4F2F0,
    accent: 0x004474F4,
    selected: 0x00282624,
    selected_ink: 0x00FFFFFF,
    tab_ink: 0x00A49E99,
    panel: 0x00151413,
    panel_ink: 0x00ECEAE8,
};
pub const DARK: Palette = Palette {
    frame: 0x00191817,
    inactive: 0x001E1D1C,
    toolbar: 0x00222120,
    field: 0x002C2B2A,
    ink: 0x00ECEAE8,
    field_ink: 0x00F2F1F0,
    accent: 0x00F2A868,
    selected: 0x0031302F,
    selected_ink: 0x00FFFFFF,
    tab_ink: 0x00B4B2B0,
    panel: 0x001B1A19,
    panel_ink: 0x00ECEAE8,
};
pub const LIGHT: Palette = Palette {
    frame: 0x00ECEBE9,
    inactive: 0x00F1F0EE,
    toolbar: 0x00FAF9F8,
    field: 0x00F0EFED,
    ink: 0x00362F2D,
    field_ink: 0x00362F2D,
    accent: 0x00385CE0,
    selected: 0x00FFFFFF,
    selected_ink: 0x002A2523,
    tab_ink: 0x0078726E,
    panel: 0x00FAF9F9,
    panel_ink: 0x00362F2D,
};
impl Default for Palette {
    fn default() -> Self {
        SILENTFOX
    }
}
thread_local! {
    static PALETTE: Cell<Palette> = const { Cell::new(SILENTFOX) };
    static ARTWORK: RefCell<Option<ThemeArtwork>> = const { RefCell::new(None) };
    static HEADER_CACHE: RefCell<Option<HeaderCache>> = const { RefCell::new(None) };
}
struct HeaderCache {
    key: String,
    dark: bool,
    width: i32,
    height: i32,
    stamp: u64,
    mem_dc: isize,
    dib: isize,
    old_bmp: isize,
    bits: *mut u8,
}
impl Drop for HeaderCache {
    fn drop(&mut self) {
        unsafe {
            use windows_sys::Win32::Graphics::Gdi::{DeleteDC, DeleteObject, SelectObject};
            if self.mem_dc != 0 {
                if self.old_bmp != 0 {
                    SelectObject(self.mem_dc, self.old_bmp);
                }
                DeleteDC(self.mem_dc);
            }
            if self.dib != 0 {
                DeleteObject(self.dib);
            }
        }
    }
}
pub fn clear_header_cache() {
    HEADER_CACHE.with(|cache| {
        if let Ok(mut slot) = cache.try_borrow_mut() {
            slot.take();
        }
    });
}
struct ThemeArtwork {
    key: String,
    dark: bool,
    palette: Palette,
    layers: Vec<Layer>,
    started: Instant,
}
impl ThemeArtwork {
    fn frame_signature(&self, elapsed: std::time::Duration) -> u64 {
        self.layers.iter().fold(0u64, |acc, layer| {
            acc.wrapping_mul(193)
                .wrapping_add(layer.image.frame(elapsed).0 as u64 + 1)
        })
    }
}
pub fn apply(prefs: &crate::personalize::Prefs) {
    let fallback = prefs.palette();
    if !prefs.show_theme_banners {
        PALETTE.set(fallback);
        ARTWORK.set(None);
        clear_header_cache();
        return;
    }
    let Some(key) = prefs
        .active_theme()
        .and_then(|theme| theme.archive.as_ref())
        .filter(|key| key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit()))
    else {
        PALETTE.set(fallback);
        ARTWORK.set(None);
        clear_header_cache();
        return;
    };
    let dark = prefs.appearance == 2;
    ARTWORK.with(|state| {
        if let Some(art) = state
            .borrow()
            .as_ref()
            .filter(|art| &art.key == key && art.dark == dark)
        {
            PALETTE.set(art.palette);
            return;
        }
        clear_header_cache();
        let (palette, layers) = theme_directory()
            .ok()
            .and_then(|dir| File::open(dir.join(format!("{key}.xpi"))).ok())
            .and_then(|file| zip::ZipArchive::new(file).ok())
            .and_then(|mut archive| {
                let manifest = read_manifest(&mut archive).ok()?;
                let theme = if dark && manifest["dark_theme"].is_object() {
                    &manifest["dark_theme"]
                } else {
                    &manifest["theme"]
                };
                Some((
                    palette_from(theme).unwrap_or(fallback),
                    load_layers(&mut archive, theme),
                ))
            })
            .unwrap_or_else(|| (fallback, Vec::new()));
        PALETTE.set(palette);
        state.replace(Some(ThemeArtwork {
            key: key.clone(),
            dark,
            palette,
            layers,
            started: Instant::now(),
        }));
    });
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

pub fn outline(surface: u32) -> u32 {
    if crate::chrome::relative_luminance(surface) < 0.35 {
        mix(surface, 0x00ff_ffff, 28)
    } else {
        mix(surface, 0x0000_0000, 20)
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Imported {
    pub name: String,
    pub palette: Palette,
    #[serde(default)]
    pub dark_palette: Option<Palette>,
    #[serde(default)]
    pub archive: Option<String>,
}

fn color(value: &Value, base: u32) -> Option<u32> {
    let channels = if let Some(text) = value.as_str() {
        let [red, green, blue, alpha] = csscolorparser::parse(text).ok()?.to_rgba8();
        let bgr = u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16);
        return Some(mix(base, bgr, (u32::from(alpha) * 100 + 127) / 255));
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

fn read_manifest(archive: &mut zip::ZipArchive<File>) -> Result<Value, String> {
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
    serde_json::from_slice(&bytes).map_err(|error| error.to_string())
}
fn palette_from(theme: &Value) -> Option<Palette> {
    let colors = theme["colors"].as_object()?;
    let get = |key: &str, default| {
        colors
            .get(key)
            .and_then(|v| color(v, default))
            .unwrap_or(default)
    };
    let theme_frame = ["frame", "accentcolor"]
        .into_iter()
        .find_map(|key| colors.get(key).and_then(|v| color(v, SILENTFOX.frame)));
    let frame = theme_frame.unwrap_or(SILENTFOX.frame);
    let toolbar = get("toolbar", theme_frame.unwrap_or(SILENTFOX.toolbar));
    let ink = get(
        "toolbar_text",
        get(
            "bookmark_text",
            get("tab_background_text", get("textcolor", SILENTFOX.ink)),
        ),
    );
    let field = colors
        .get("toolbar_field")
        .and_then(|value| color(value, SILENTFOX.field))
        .unwrap_or_else(|| {
            if theme_frame.is_some() || colors.contains_key("toolbar") {
                mix(toolbar, ink, 12)
            } else {
                SILENTFOX.field
            }
        });
    let tab_ink = get("tab_background_text", ink);
    let selected = get("tab_selected", toolbar);
    let panel = get("ntp_background", SILENTFOX.panel);
    Some(Palette {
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
        panel_ink: get("ntp_text", SILENTFOX.panel_ink),
    })
}
pub fn import(path: &Path) -> Result<Imported, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    if file.metadata().map_err(|error| error.to_string())?.len() > 32 << 20 {
        return Err("The theme exceeds 32 MiB.".into());
    }
    let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
    let manifest = read_manifest(&mut archive)?;
    let palette =
        palette_from(&manifest["theme"]).ok_or("Choose a Firefox static theme with colors.")?;
    let name = manifest["name"]
        .as_str()
        .filter(|name| !name.starts_with("__MSG_"))
        .unwrap_or("Imported Firefox theme");
    Ok(Imported {
        name: name.chars().filter(|c| !c.is_control()).take(70).collect(),
        palette,
        dark_palette: palette_from(&manifest["dark_theme"]),
        archive: None,
    })
}

fn theme_directory() -> std::io::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("silentfox-themes"))
}
pub fn install(path: &Path) -> Result<Imported, String> {
    let mut imported = import(path)?;
    let save = || -> std::io::Result<String> {
        let dir = theme_directory()?;
        fs::create_dir_all(&dir)?;
        let bytes = fs::read(path)?;
        let hash = silentfox::sha256_hex(&bytes);
        let target = dir.join(format!("{hash}.xpi"));
        if !target.is_file() {
            let mut temp = tempfile::NamedTempFile::new_in(&dir)?;
            temp.write_all(&bytes)?;
            temp.persist(&target)?;
        }
        Ok(hash)
    };
    imported.archive = Some(save().map_err(|error| error.to_string())?);
    Ok(imported)
}

struct Layer {
    image: Artwork,
    alignment: String,
    tiling: String,
    size: String,
}
fn load_layers(archive: &mut zip::ZipArchive<File>, theme: &Value) -> Vec<Layer> {
    let images = &theme["images"];
    let properties = &theme["properties"];
    let mut layers = Vec::new();
    let mut budget = 48 << 20;
    let mut add = |asset: &Value, alignment: &str, tiling: &str, size: &str| {
        let decoded = if let Some(path) = asset.as_str() {
            let Ok(entry) = archive.by_name(path.trim_start_matches('/')) else {
                return;
            };
            const MAX_IMAGE: u64 = 4 << 20;
            let mut bytes = Vec::new();
            if entry.take(MAX_IMAGE + 1).read_to_end(&mut bytes).is_err()
                || bytes.len() as u64 > MAX_IMAGE
            {
                return;
            }
            theme_artwork::decode(path, &bytes, budget)
        } else {
            theme_artwork::gradient(asset)
        };
        let Some(image) = decoded.filter(|image| image.bytes() <= budget) else {
            return;
        };
        budget -= image.bytes();
        let size = if asset.is_object() && size == "auto" {
            "100% 100%"
        } else {
            size
        };
        layers.push(Layer {
            image,
            alignment: alignment.into(),
            tiling: tiling.into(),
            size: size.into(),
        });
    };
    if let Some(backgrounds) = images["additional_backgrounds"].as_array() {
        let prop = |key: &str, index: usize, default| {
            properties[key]
                .as_array()
                .filter(|values| !values.is_empty())
                .and_then(|values| values[index % values.len()].as_str())
                .unwrap_or(default)
        };
        for (index, layer) in backgrounds.iter().take(6).enumerate().rev() {
            add(
                layer,
                prop("additional_backgrounds_alignment", index, "right top"),
                prop("additional_backgrounds_tiling", index, "no-repeat"),
                prop("additional_backgrounds_size", index, "auto"),
            );
        }
    }
    if !images["theme_frame"].is_null() {
        add(&images["theme_frame"], "right top", "no-repeat", "auto");
    }
    layers
}

#[derive(Clone, Serialize)]
pub struct PreviewLayer {
    pub css_image: String,
    pub position: String,
    pub repeat: String,
    pub size: String,
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn is_animated_bytes(format: image::ImageFormat, bytes: &[u8]) -> bool {
    use std::io::Cursor;
    match format {
        image::ImageFormat::Gif => image::codecs::gif::GifDecoder::new(Cursor::new(bytes))
            .ok()
            .and_then(|d| {
                use image::AnimationDecoder;
                let mut frames = d.into_frames();
                let _ = frames.next()?;
                Some(frames.next().is_some())
            })
            .unwrap_or(false),
        image::ImageFormat::Png => image::codecs::png::PngDecoder::new(Cursor::new(bytes))
            .ok()
            .and_then(|d| d.is_apng().ok())
            .unwrap_or(false),
        image::ImageFormat::WebP => image::codecs::webp::WebPDecoder::new(Cursor::new(bytes))
            .ok()
            .map(|d| d.has_animation())
            .unwrap_or(false),
        _ => false,
    }
}

fn encode_preview_asset(
    archive: &mut zip::ZipArchive<File>,
    asset: &Value,
    alignment: &str,
    tiling: &str,
    explicit_size: &str,
) -> Option<PreviewLayer> {
    if let Some(obj) = asset.as_object() {
        let (kind, val) = obj.iter().next()?;
        let body = val.as_str()?;
        let allowed = matches!(
            kind.as_str(),
            "linear-gradient"
                | "radial-gradient"
                | "conic-gradient"
                | "repeating-linear-gradient"
                | "repeating-radial-gradient"
                | "repeating-conic-gradient"
        );
        if !allowed || body.len() > 2048 || body.contains([';', '"', '\'', '<', '>']) {
            return None;
        }
        return Some(PreviewLayer {
            css_image: format!("{kind}({body})"),
            position: alignment.into(),
            repeat: tiling.into(),
            size: if explicit_size == "auto" {
                "100% 100%".into()
            } else {
                explicit_size.into()
            },
        });
    }

    let path = asset.as_str()?;
    let entry = archive.by_name(path.trim_start_matches('/')).ok()?;
    const MAX_PREVIEW_ASSET: u64 = 4 << 20;
    let mut bytes = Vec::new();
    entry
        .take(MAX_PREVIEW_ASSET + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_PREVIEW_ASSET {
        return None;
    }

    let lower = path.to_ascii_lowercase();
    if lower.ends_with(".svg") {
        if bytes.len() > 512 << 10 {
            return None;
        }
        let b64 = base64_encode(&bytes);
        return Some(PreviewLayer {
            css_image: format!("url('data:image/svg+xml;base64,{b64}')"),
            position: alignment.into(),
            repeat: tiling.into(),
            size: if explicit_size == "auto" {
                "auto 100%".into()
            } else {
                explicit_size.into()
            },
        });
    }

    let format = image::guess_format(&bytes).ok()?;
    let animated = is_animated_bytes(format, &bytes);
    let (mut w, mut h) = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format)
        .into_dimensions()
        .unwrap_or((0, 0));

    let (mime, final_bytes): (&str, Vec<u8>) = if animated {
        if bytes.len() > (2 << 20) {
            return None;
        }
        let mime = match format {
            image::ImageFormat::Gif => "image/gif",
            image::ImageFormat::WebP => "image/webp",
            _ => "image/png",
        };
        (mime, bytes)
    } else if h > 220 || w > 1800 || bytes.len() > 180_000 {
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
        let mut lim = image::Limits::default();
        lim.max_image_width = Some(10000);
        lim.max_image_height = Some(4096);
        lim.max_alloc = Some(64 << 20);
        reader.limits(lim);
        let img = reader.decode().ok()?;
        let scale = (200.0_f32 / img.height().max(1) as f32)
            .min(1600.0_f32 / img.width().max(1) as f32)
            .min(1.0);
        let nw = ((img.width() as f32 * scale).round() as u32).max(1);
        let nh = ((img.height() as f32 * scale).round() as u32).max(1);
        let resized = if nw < img.width() || nh < img.height() {
            img.resize_exact(nw, nh, image::imageops::FilterType::Triangle)
        } else {
            img
        };
        w = resized.width();
        h = resized.height();
        let mut out = Vec::new();
        if format == image::ImageFormat::Jpeg {
            let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85);
            enc.encode_image(&resized.to_rgb8()).ok()?;
            ("image/jpeg", out)
        } else {
            resized
                .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
                .ok()?;
            ("image/png", out)
        }
    } else {
        let mime = match format {
            image::ImageFormat::Png => "image/png",
            image::ImageFormat::Jpeg => "image/jpeg",
            image::ImageFormat::Gif => "image/gif",
            image::ImageFormat::WebP => "image/webp",
            _ => "image/png",
        };
        (mime, bytes)
    };

    let size = if explicit_size != "auto" {
        explicit_size.to_owned()
    } else if h > 104 {
        "auto 100%".to_owned()
    } else if w > 0 {
        "auto".to_owned()
    } else {
        "auto 100%".to_owned()
    };

    let b64 = base64_encode(&final_bytes);
    Some(PreviewLayer {
        css_image: format!("url('data:{mime};base64,{b64}')"),
        position: alignment.into(),
        repeat: tiling.into(),
        size,
    })
}

pub fn preview_layers(archive_key: &str, dark: bool) -> Vec<PreviewLayer> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    if archive_key.len() != 64 || !archive_key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Vec::new();
    }
    static CACHE: OnceLock<Mutex<HashMap<(String, bool), Vec<PreviewLayer>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let cache_key = (archive_key.to_owned(), dark);
    if let Ok(guard) = cache.lock() {
        if let Some(hit) = guard.get(&cache_key) {
            return hit.clone();
        }
    }

    let layers = (|| -> Option<Vec<PreviewLayer>> {
        let dir = theme_directory().ok()?;
        let file = File::open(dir.join(format!("{archive_key}.xpi"))).ok()?;
        let mut archive = zip::ZipArchive::new(file).ok()?;
        let manifest = read_manifest(&mut archive).ok()?;
        let theme = if dark && manifest["dark_theme"].is_object() {
            &manifest["dark_theme"]
        } else {
            &manifest["theme"]
        };
        let images = &theme["images"];
        let properties = &theme["properties"];
        let mut out = Vec::new();

        // CSS stacks first background on top, matching Firefox where theme_frame sits above additional_backgrounds.
        let frame_asset = if !images["theme_frame"].is_null() {
            Some(&images["theme_frame"])
        } else if !images["headerURL"].is_null() {
            Some(&images["headerURL"])
        } else {
            None
        };
        if let Some(asset) = frame_asset {
            if let Some(layer) =
                encode_preview_asset(&mut archive, asset, "right top", "no-repeat", "auto")
            {
                out.push(layer);
            }
        }
        if let Some(backgrounds) = images["additional_backgrounds"].as_array() {
            let prop = |key: &str, index: usize, default: &'static str| {
                properties[key]
                    .as_array()
                    .filter(|values| !values.is_empty())
                    .and_then(|values| values[index % values.len()].as_str())
                    .unwrap_or(default)
            };
            for (index, asset) in backgrounds.iter().take(6).enumerate() {
                if let Some(layer) = encode_preview_asset(
                    &mut archive,
                    asset,
                    prop("additional_backgrounds_alignment", index, "right top"),
                    prop("additional_backgrounds_tiling", index, "no-repeat"),
                    prop("additional_backgrounds_size", index, "auto"),
                ) {
                    out.push(layer);
                }
            }
        }
        Some(out)
    })()
    .unwrap_or_default();

    if let Ok(mut guard) = cache.lock() {
        guard.insert(cache_key, layers.clone());
    }
    layers
}

pub const ARTWORK_TIMER: usize = 0xC072;
const TOOLBAR_BOTTOM: windows_sys::core::PCWSTR = windows_sys::w!("SilentFoxThemeToolbarBottom");

pub unsafe fn set_toolbar_edge(hwnd: isize, bottom: i32) {
    windows_sys::Win32::UI::WindowsAndMessaging::SetPropW(hwnd, TOOLBAR_BOTTOM, bottom as isize);
}
pub unsafe fn toolbar_bottom(hwnd: isize) -> i32 {
    let height = windows_sys::Win32::UI::WindowsAndMessaging::GetPropW(hwnd, TOOLBAR_BOTTOM) as i32;
    if height > 0 {
        height
    } else {
        107
    }
}
pub fn animation_stamp() -> Option<u64> {
    ARTWORK.with(|state| {
        let state = state.borrow();
        let art = state.as_ref()?;
        let elapsed = art.started.elapsed();
        let mut frames = art
            .layers
            .iter()
            .filter(|layer| layer.image.animating(elapsed));
        let first = frames.next()?.image.frame(elapsed).0 as u64;
        Some(frames.fold(first, |stamp, layer| {
            stamp * 193 + layer.image.frame(elapsed).0 as u64
        }))
    })
}
pub fn next_animation_delay_ms() -> Option<u32> {
    ARTWORK.with(|state| {
        let state = state.borrow();
        let art = state.as_ref()?;
        let elapsed = art.started.elapsed();
        art.layers
            .iter()
            .filter_map(|layer| layer.image.next_delay_ms(elapsed))
            .min()
    })
}
pub unsafe fn arm_animation(hwnd: isize) {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    if IsIconic(hwnd) == 0 && IsWindowVisible(hwnd) != 0 {
        if let Some(delay) = next_animation_delay_ms() {
            SetTimer(hwnd, ARTWORK_TIMER, delay.clamp(16, 500), None);
            return;
        }
    }
    KillTimer(hwnd, ARTWORK_TIMER);
}

unsafe fn render_layers_into_graphics(
    graphics: *mut windows_sys::Win32::Graphics::GdiPlus::GpGraphics,
    layers: &[Layer],
    (width, height): (i32, i32),
    (origin_x, origin_y): (i32, i32),
    clip_right: i32,
    elapsed: std::time::Duration,
) {
    use windows_sys::Win32::Graphics::GdiPlus::*;
    const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x26200A;
    for layer in layers {
        let image = &layer.image;
        let (_, pixels) = image.frame(elapsed);
        let mut bitmap = std::ptr::null_mut();
        if GdipCreateBitmapFromScan0(
            image.width,
            image.height,
            image.width * 4,
            PIXEL_FORMAT_32BPP_ARGB,
            pixels.as_ptr(),
            &mut bitmap,
        ) != 0
        {
            continue;
        }
        let scale = match layer.size.as_str() {
            "cover" => {
                (width as f32 / image.width as f32).max(height as f32 / image.height as f32)
            }
            "contain" => {
                (width as f32 / image.width as f32).min(height as f32 / image.height as f32)
            }
            _ => 1.0,
        };
        let mut dimensions = layer.size.split_whitespace();
        let dimension = |value: Option<&str>, extent: i32, natural: i32| {
            let pixels = value.and_then(|value| {
                if let Some(value) = value.strip_suffix('%') {
                    value
                        .parse::<f32>()
                        .ok()
                        .map(|fraction| extent as f32 * fraction / 100.0)
                } else {
                    value.strip_suffix("px")?.parse().ok()
                }
            });
            pixels
                .unwrap_or(natural as f32 * scale)
                .round()
                .clamp(1.0, 16384.0) as i32
        };
        let image_width = dimension(dimensions.next(), width, image.width);
        let image_height = dimension(dimensions.next(), height, image.height);
        let has = |keyword| {
            layer
                .alignment
                .split_whitespace()
                .any(|word| word == keyword)
        };
        let x = if has("left") {
            0
        } else if has("right") {
            width - image_width
        } else {
            (width - image_width) / 2
        };
        let y = if has("bottom") {
            height - image_height
        } else if has("top") {
            0
        } else {
            (height - image_height) / 2
        };
        let repeat_x = matches!(layer.tiling.as_str(), "repeat" | "repeat-x") && image_width >= 4;
        let repeat_y = matches!(layer.tiling.as_str(), "repeat" | "repeat-y") && image_height >= 4;
        let x = if repeat_x {
            x.rem_euclid(image_width) - image_width
        } else {
            x
        };
        let y = if repeat_y {
            y.rem_euclid(image_height) - image_height
        } else {
            y
        };
        let end_x = if repeat_x { width } else { x + 1 };
        let end_y = if repeat_y { height } else { y + 1 };
        for tile_y in (y..end_y).step_by(image_height as usize) {
            for tile_x in (x..end_x).step_by(image_width as usize) {
                if tile_x + image_width <= origin_x || tile_x >= origin_x + clip_right {
                    continue;
                }
                GdipDrawImageRectI(
                    graphics,
                    bitmap,
                    tile_x - origin_x,
                    tile_y - origin_y,
                    image_width,
                    image_height,
                );
            }
        }
        GdipDisposeImage(bitmap);
    }
}

unsafe fn ensure_header_cache(
    art: &ThemeArtwork,
    width: i32,
    height: i32,
    stamp: u64,
    elapsed: std::time::Duration,
) -> Option<isize> {
    use windows_sys::Win32::Graphics::{Gdi::*, GdiPlus::*};
    if width <= 0 || height <= 0 || width > 8192 || height > 512 {
        return None;
    }
    HEADER_CACHE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(cache) = slot.as_ref() {
            if cache.width == width
                && cache.height == height
                && cache.stamp == stamp
                && cache.dark == art.dark
                && cache.key == art.key
            {
                return Some(cache.mem_dc);
            }
        }
        let need_alloc = slot
            .as_ref()
            .is_none_or(|c| c.width != width || c.height != height);
        if need_alloc {
            slot.take();
            let screen_dc = GetDC(0);
            if screen_dc == 0 {
                return None;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            ReleaseDC(0, screen_dc);
            if mem_dc == 0 {
                return None;
            }
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits = std::ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0);
            if dib == 0 || bits.is_null() {
                if dib != 0 {
                    DeleteObject(dib);
                }
                DeleteDC(mem_dc);
                return None;
            }
            let old_bmp = SelectObject(mem_dc, dib);
            *slot = Some(HeaderCache {
                key: String::new(),
                dark: false,
                width,
                height,
                stamp: 0,
                mem_dc,
                dib,
                old_bmp,
                bits: bits.cast(),
            });
        }
        let cache = slot.as_mut()?;
        std::ptr::write_bytes(cache.bits, 0, (width as usize) * (height as usize) * 4);
        const PIXEL_FORMAT_32BPP_PARGB: i32 = 0x000E_200B;
        let mut gp_bmp = std::ptr::null_mut();
        if GdipCreateBitmapFromScan0(
            width,
            height,
            width * 4,
            PIXEL_FORMAT_32BPP_PARGB,
            cache.bits,
            &mut gp_bmp,
        ) != 0
            || gp_bmp.is_null()
        {
            return None;
        }
        let mut graphics = std::ptr::null_mut();
        let ok = GdipGetImageGraphicsContext(gp_bmp.cast(), &mut graphics) == 0
            && !graphics.is_null();
        if ok {
            render_layers_into_graphics(
                graphics,
                &art.layers,
                (width, height),
                (0, 0),
                width,
                elapsed,
            );
            GdipDeleteGraphics(graphics);
        }
        GdipDisposeImage(gp_bmp.cast());
        if !ok {
            return None;
        }
        cache.key.clear();
        cache.key.push_str(&art.key);
        cache.dark = art.dark;
        cache.stamp = stamp;
        Some(cache.mem_dc)
    })
}

pub unsafe fn paint_header(
    dc: isize,
    hwnd: isize,
    rect: windows_sys::Win32::Foundation::RECT,
) -> bool {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::{Gdi::*, GdiPlus::*},
        UI::WindowsAndMessaging::*,
    };
    ARTWORK.with(|state| {
        let art = state.borrow();
        let Some(art) = art.as_ref() else {
            return false;
        };
        if art.layers.is_empty() {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        let mut available: RECT = std::mem::zeroed();
        let mut origin: POINT = std::mem::zeroed();
        GetClientRect(root, &mut available);
        MapWindowPoints(hwnd, root, &mut origin, 1);
        let height = toolbar_bottom(root).min(available.bottom);
        let bottom = rect.bottom.min(height - origin.y);
        if available.right <= 0 || bottom <= rect.top {
            return false;
        }
        let width = available.right;
        let elapsed = art.started.elapsed();
        let stamp = art.frame_signature(elapsed);
        if let Some(cached_dc) = ensure_header_cache(art, width, height, stamp, elapsed) {
            let src_left = (origin.x + rect.left).max(0);
            let src_top = (origin.y + rect.top).max(0);
            let src_right = (origin.x + rect.right).min(width);
            let src_bottom = (origin.y + bottom).min(height);
            if src_right > src_left && src_bottom > src_top {
                let copy_w = src_right - src_left;
                let copy_h = src_bottom - src_top;
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                GdiAlphaBlend(
                    dc,
                    src_left - origin.x,
                    src_top - origin.y,
                    copy_w,
                    copy_h,
                    cached_dc,
                    src_left,
                    src_top,
                    copy_w,
                    copy_h,
                    blend,
                );
            }
            return true;
        }
        let mut graphics = std::ptr::null_mut();
        if GdipCreateFromHDC(dc, &mut graphics) != 0 {
            return false;
        }
        GdipSetClipRectI(
            graphics,
            rect.left,
            rect.top,
            rect.right - rect.left,
            bottom - rect.top,
            CombineModeIntersect,
        );
        render_layers_into_graphics(
            graphics,
            &art.layers,
            (width, height),
            (origin.x, origin.y),
            rect.right,
            elapsed,
        );
        GdipDeleteGraphics(graphics);
        true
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
    assert_eq!(imported.palette.field, mix(SILENTFOX.field, 0x0000ff, 50));
    assert_eq!(imported.palette.ink, 0xffffff);
    assert_eq!(imported.palette.accent, 0x00ff00);
    assert_eq!(imported.palette.panel, SILENTFOX.panel);
    let legacy =
        palette_from(&serde_json::json!({"colors": {"accentcolor":"#26527f","textcolor":"#fff"}}))
            .unwrap();
    assert_eq!(legacy.toolbar, legacy.frame);
    assert_ne!(legacy.field, SILENTFOX.field);
    assert_eq!(legacy.ink, 0xffffff);
}
