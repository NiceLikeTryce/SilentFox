use image::{AnimationDecoder, ImageDecoder, RgbaImage};
use serde_json::Value;
use std::{io::Cursor, time::Duration};

const MAX_PIXELS: usize = 4_194_304;
const MAX_FRAMES: usize = 192;

pub struct Artwork {
    frames: Vec<(Vec<u8>, Duration)>,
    pub width: i32,
    pub height: i32,
    repeat: Option<u32>,
    total: Duration,
}
impl Artwork {
    fn still(frame: RgbaImage) -> Self {
        let width = frame.width() as i32;
        let height = frame.height() as i32;
        Self {
            frames: vec![(bgra(frame), Duration::ZERO)],
            width,
            height,
            repeat: Some(1),
            total: Duration::ZERO,
        }
    }
    pub fn frame(&self, elapsed: Duration) -> (usize, &[u8]) {
        if self.total.is_zero() {
            return (0, &self.frames[0].0);
        }
        let cycle = self.total.as_millis();
        let millis = elapsed.as_millis();
        if self
            .repeat
            .is_some_and(|repeat| millis >= u128::from(repeat) * cycle)
        {
            let index = self.frames.len() - 1;
            return (index, &self.frames[index].0);
        }
        let offset = millis % cycle;
        let index = self
            .frames
            .partition_point(|(_, end)| end.as_millis() <= offset);
        (index, &self.frames[index].0)
    }
    pub fn animating(&self, elapsed: Duration) -> bool {
        !self.total.is_zero()
            && self
                .repeat
                .is_none_or(|repeat| elapsed < self.total * repeat)
    }
    pub fn next_delay_ms(&self, elapsed: Duration) -> Option<u32> {
        if !self.animating(elapsed) {
            return None;
        }
        let cycle = self.total.as_millis();
        if cycle == 0 {
            return None;
        }
        let offset = elapsed.as_millis() % cycle;
        let index = self
            .frames
            .partition_point(|(_, end)| end.as_millis() <= offset)
            .min(self.frames.len() - 1);
        let remaining = self.frames[index].1.as_millis().saturating_sub(offset);
        Some(remaining.clamp(16, 1000) as u32)
    }
    pub fn bytes(&self) -> usize {
        self.frames.iter().map(|(pixels, _)| pixels.len()).sum()
    }
}
fn bgra(image: RgbaImage) -> Vec<u8> {
    let mut pixels = image.into_raw();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    pixels
}
fn limits() -> image::Limits {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(2048);
    limits.max_alloc = Some(16 << 20);
    limits
}

pub fn decode(path: &str, bytes: &[u8], budget: usize) -> Option<Artwork> {
    if path.to_ascii_lowercase().ends_with(".svg") {
        return svg(bytes, budget);
    }
    let format = image::guess_format(bytes).ok()?;
    let supported_size = |(width, height): (u32, u32)| {
        u64::from(width) * u64::from(height) <= (budget / 4).min(MAX_PIXELS) as u64
    };
    match format {
        image::ImageFormat::Png => {
            let png =
                image::codecs::png::PngDecoder::with_limits(Cursor::new(bytes), limits()).ok()?;
            if png.is_apng().ok()? {
                if !supported_size(png.dimensions()) {
                    return None;
                }
                return decode_frames(png.apng().ok()?, budget);
            }
        }
        image::ImageFormat::Gif => {
            let mut gif = image::codecs::gif::GifDecoder::new(Cursor::new(bytes)).ok()?;
            gif.set_limits(limits()).ok()?;
            if !supported_size(gif.dimensions()) {
                return None;
            }
            return decode_frames(gif, budget);
        }
        image::ImageFormat::WebP => {
            let mut webp = image::codecs::webp::WebPDecoder::new(Cursor::new(bytes)).ok()?;
            webp.set_limits(limits()).ok()?;
            if webp.has_animation() {
                if !supported_size(webp.dimensions()) {
                    return None;
                }
                return decode_frames(webp, budget);
            }
        }
        _ => {}
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    let image = reader.decode().ok()?.into_rgba8();
    (image.as_raw().len() <= budget).then(|| Artwork::still(image))
}

fn decode_frames<'a>(decoder: impl AnimationDecoder<'a>, budget: usize) -> Option<Artwork> {
    let repeat = match decoder.loop_count() {
        image::metadata::LoopCount::Infinite => None,
        image::metadata::LoopCount::Finite(count) => Some(count.get()),
    };
    let mut frames = Vec::new();
    let mut total = Duration::ZERO;
    let mut allocated = 0;
    let mut dimensions = (0, 0);
    for frame in decoder.into_frames().take(MAX_FRAMES + 1) {
        let frame = frame.ok()?;
        allocated += frame.buffer().as_raw().len();
        if allocated > budget || frames.len() == MAX_FRAMES {
            frames.truncate(1);
            total = Duration::ZERO;
            break;
        }
        dimensions = frame.buffer().dimensions();
        let (numerator, denominator) = frame.delay().numer_denom_ms();
        let ms = (numerator as f64 / denominator.max(1) as f64).round() as u64;
        total += Duration::from_millis(ms.clamp(20, 60_000));
        frames.push((bgra(frame.into_buffer()), total));
    }
    (!frames.is_empty()).then_some(Artwork {
        total: if frames.len() > 1 {
            total
        } else {
            Duration::ZERO
        },
        frames,
        repeat,
        width: dimensions.0 as i32,
        height: dimensions.1 as i32,
    })
}

fn svg_options() -> resvg::usvg::Options<'static> {
    resvg::usvg::Options {
        max_depth: 96,
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

pub fn svg_icon(input: &[u8], side: u32) -> Option<RgbaImage> {
    if input.len() > 512 << 10 {
        return None;
    }
    let text = std::str::from_utf8(input).ok()?;
    let tree = resvg::usvg::Tree::from_str(text, &svg_options()).ok()?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let width = (size.width() * scale).ceil().clamp(1., side as f32) as u32;
    let height = (size.height() * scale).ceil().clamp(1., side as f32) as u32;
    render_svg(&tree, width, height, scale)
}

fn svg(input: &[u8], budget: usize) -> Option<Artwork> {
    if input.len() > 512 << 10 {
        return None;
    }
    let text = std::str::from_utf8(input).ok()?;
    let options = svg_options();
    let tree = resvg::usvg::Tree::from_str(text, &options).ok()?;
    let size = tree.size();
    let scale = (8192.0 / size.width())
        .min(2048.0 / size.height())
        .min((MAX_PIXELS as f32 / (size.width() * size.height())).sqrt())
        .min(1.0);
    let width = (size.width() * scale).ceil() as u32;
    let height = (size.height() * scale).ceil() as u32;
    let pixels = width as usize * height as usize;
    if pixels == 0 || pixels > (budget / 4).min(MAX_PIXELS) {
        return None;
    }
    if let Some(timeline) = crate::theme_svg::Timeline::read(text) {
        // Bound the amount of XML we reparse when a theme first loads.
        let work_limit = (8 << 20) / input.len().max(1);
        let count = ((timeline.duration * 24.0).ceil() as usize)
            .max(2)
            .min(96)
            .min(work_limit)
            .min(budget / (pixels * 4));
        if count >= 2 {
            let mut frames = Vec::with_capacity(count);
            let step = timeline.duration / count as f32;
            for index in 0..count {
                let time = if index + 1 == count && !timeline.looping {
                    timeline.duration + 0.000001
                } else {
                    index as f32 * step
                };
                let xml = timeline.render_at(time);
                let Some(frame) = resvg::usvg::Tree::from_str(&xml, &options)
                    .ok()
                    .and_then(|tree| render_svg(&tree, width, height, scale))
                else {
                    break;
                };
                frames.push((
                    bgra(frame),
                    Duration::from_secs_f32((index + 1) as f32 * step),
                ));
            }
            if frames.len() == count {
                return Some(Artwork {
                    frames,
                    width: width as i32,
                    height: height as i32,
                    total: Duration::from_secs_f32(timeline.duration),
                    repeat: (!timeline.looping).then_some(1),
                });
            }
        }
    }
    render_svg(&tree, width, height, scale).map(Artwork::still)
}
fn render_svg(tree: &resvg::usvg::Tree, width: u32, height: u32, scale: f32) -> Option<RgbaImage> {
    let mut buffer = resvg::tiny_skia::Pixmap::new(width, height)?;
    resvg::render(
        tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut buffer.as_mut(),
    );
    let mut pixels = buffer.take();
    for rgba in pixels.chunks_exact_mut(4) {
        let alpha = u32::from(rgba[3]);
        if alpha > 0 && alpha < 255 {
            for channel in &mut rgba[..3] {
                *channel = (u32::from(*channel) * 255 / alpha).min(255) as u8;
            }
        }
    }
    RgbaImage::from_raw(width, height, pixels)
}

// Split CSS arguments without splitting functional colors such as rgba(…).
fn arguments(value: &str) -> Option<Vec<&str>> {
    if value.len() > 4096 {
        return None;
    }
    let mut depth = 0usize;
    let mut start = 0;
    let mut parts = Vec::new();
    for (index, c) in value.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.checked_sub(1)?,
            ',' if depth == 0 => {
                parts.push(value[start..index].trim());
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(value[start..].trim());
    (depth == 0 && (2..=32).contains(&parts.len())).then_some(parts)
}
fn angle(value: &str) -> Option<f32> {
    let (number, scale) = if let Some(number) = value.strip_suffix("deg") {
        (number, 1.0 / 360.0)
    } else if let Some(number) = value.strip_suffix("turn") {
        (number, 1.0)
    } else if let Some(number) = value.strip_suffix("rad") {
        (number, 1.0 / std::f32::consts::TAU)
    } else {
        return None;
    };
    let turns = number.parse::<f32>().ok()? * scale;
    turns.is_finite().then_some(turns)
}
fn fraction(value: &str, conic: bool) -> Option<f32> {
    let position = value
        .strip_suffix('%')
        .and_then(|n| n.parse::<f32>().ok())
        .map(|value| value / 100.0)
        .or_else(|| conic.then(|| angle(value)).flatten())?;
    position.is_finite().then_some(position)
}

pub fn gradient(value: &Value) -> Option<Artwork> {
    let (kind, value) = value.as_object()?.iter().next()?;
    let repeating = kind.starts_with("repeating-");
    let kind = kind.strip_prefix("repeating-").unwrap_or(kind);
    let mut parts = arguments(value.as_str()?)?;
    let mut turns = 0.5;
    let mut center = (0.5, 0.5);
    let mut circle = false;
    match kind {
        "linear-gradient" => {
            if let Some(direction) = parts[0].strip_prefix("to ") {
                turns = match direction {
                    "top" => 0.,
                    "top right" | "right top" => 0.125,
                    "right" => 0.25,
                    "bottom right" | "right bottom" => 0.375,
                    "bottom" => 0.5,
                    "bottom left" | "left bottom" => 0.625,
                    "left" => 0.75,
                    "top left" | "left top" => 0.875,
                    _ => return None,
                };
                parts.remove(0);
            } else if let Some(direction) = angle(parts[0]) {
                turns = direction;
                parts.remove(0);
            }
        }
        "radial-gradient" | "conic-gradient" => {
            if kind == "conic-gradient" {
                turns = 0.0;
            }
            if let Some(head) = parts
                .first()
                .filter(|part| parse_stop(part, kind == "conic-gradient").is_none())
            {
                let (shape, position) = head.split_once(" at ").unwrap_or_else(|| {
                    head.strip_prefix("at ")
                        .map_or((*head, ""), |position| ("", position))
                });
                circle = shape.starts_with("circle");
                if let Some(from) = shape.strip_prefix("from ") {
                    turns = angle(from)?;
                }
                let mut words = position.split_whitespace();
                let axis = |value: Option<&str>| match value {
                    Some("left" | "top") => 0.0,
                    Some("right" | "bottom") => 1.0,
                    Some(value) => fraction(value, false).unwrap_or(0.5).clamp(0.0, 1.0),
                    None => 0.5,
                };
                center = (axis(words.next()), axis(words.next()));
                parts.remove(0);
            }
        }
        _ => return None,
    }
    let mut stops = parts
        .into_iter()
        .map(|part| parse_stop(part, kind == "conic-gradient"))
        .collect::<Option<Vec<_>>>()?;
    if stops.len() < 2 {
        return None;
    }
    let last = stops.len() - 1;
    stops[0].0.get_or_insert(0.0);
    stops[last].0.get_or_insert(1.0);
    let mut previous = 0;
    for end in 1..stops.len() {
        let Some(position) = stops[end].0 else {
            continue;
        };
        let first = stops[previous].0?;
        let position = position.max(first);
        let count = (end - previous) as f32;
        for (step, stop) in stops[previous + 1..=end].iter_mut().enumerate() {
            stop.0 = Some(first + (position - first) * (step + 1) as f32 / count);
        }
        previous = end;
    }
    let stops: Vec<_> = stops
        .into_iter()
        .map(|(p, c)| (p.unwrap_or_default(), c))
        .collect();
    let (dx, dy) = (turns.rem_euclid(1.) * std::f32::consts::TAU).sin_cos();
    let extent = dx.abs() + dy.abs();
    let radial_x = center.0.max(1.0 - center.0);
    let radial_y = center.1.max(1.0 - center.1);
    let radial = radial_x.hypot(radial_y);
    let first = stops[0].0;
    let period = stops[last].0 - first;
    let color_at = |p: f32| {
        let p = if repeating && period > f32::EPSILON {
            first + (p - first).rem_euclid(period)
        } else {
            p
        };
        let index = stops.partition_point(|(position, _)| *position <= p);
        if index == 0 {
            return stops[0].1;
        }
        if index == stops.len() {
            return stops[last].1;
        }
        let (a, left) = stops[index - 1];
        let (b, right) = stops[index];
        let t = (p - a) / (b - a);
        let alpha = f32::from(left[3]) * (1.0 - t) + f32::from(right[3]) * t;
        let channel = |i| {
            if alpha == 0.0 {
                return 0;
            }
            let l = f32::from(left[i]) * f32::from(left[3]) * (1.0 - t);
            let r = f32::from(right[i]) * f32::from(right[3]) * t;
            ((l + r) / alpha).round() as u8
        };
        [channel(0), channel(1), channel(2), alpha.round() as u8]
    };
    let width = 640;
    let height = 128;
    let image = RgbaImage::from_fn(width, height, |x, y| {
        let x = x as f32 / (width - 1) as f32;
        let y = y as f32 / (height - 1) as f32;
        let p = match kind {
            "linear-gradient" => 0.5 + ((x - 0.5) * dx - (y - 0.5) * dy) / extent,
            "radial-gradient" if circle => (x - center.0).hypot(y - center.1) / radial,
            "radial-gradient" => {
                ((x - center.0) / radial_x).hypot((y - center.1) / radial_y) / 2.0f32.sqrt()
            }
            _ => {
                ((x - center.0).atan2(center.1 - y) / std::f32::consts::TAU - turns).rem_euclid(1.0)
            }
        };
        image::Rgba(color_at(p))
    });
    Some(Artwork::still(image))
}
fn parse_stop(value: &str, conic: bool) -> Option<(Option<f32>, [u8; 4])> {
    if let Ok(color) = csscolorparser::parse(value) {
        return Some((None, color.to_rgba8()));
    }
    let (color, position) = value.rsplit_once(char::is_whitespace)?;
    let color = csscolorparser::parse(color.trim()).ok()?.to_rgba8();
    Some((Some(fraction(position.trim(), conic)?), color))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn decodes_animated_svg_and_gif() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
          <rect x="0" width="2" height="8" fill="#ff0000">
            <animate attributeName="x" values="0;6" dur="1s" repeatCount="indefinite" />
          </rect>
        </svg>"##;
        let art = decode("animated.svg", svg, 4096).unwrap();
        let start = art.frame(Duration::ZERO).1;
        let later = art.frame(Duration::from_millis(700)).1;
        assert_eq!(&start[..4], &[0, 0, 255, 255]);
        assert_eq!(&later[..4], &[0, 0, 0, 0]);
        assert!(art.animating(Duration::from_secs(5)));

        let mut gif = Vec::new();
        let mut encoder = image::codecs::gif::GifEncoder::new(&mut gif);
        encoder
            .set_repeat(image::codecs::gif::Repeat::Infinite)
            .unwrap();
        for rgba in [[255, 0, 0, 255], [0, 0, 255, 255]] {
            encoder
                .encode_frame(image::Frame::from_parts(
                    RgbaImage::from_pixel(4, 4, image::Rgba(rgba)),
                    0,
                    0,
                    image::Delay::from_numer_denom_ms(150, 1),
                ))
                .unwrap();
        }
        drop(encoder);
        let art = decode("animated.gif", &gif, 1024).unwrap();
        assert_eq!(&art.frame(Duration::ZERO).1[..4], &[0, 0, 255, 255]);
        assert_eq!(
            &art.frame(Duration::from_millis(150)).1[..4],
            &[255, 0, 0, 255]
        );
    }

    #[test]
    fn svg_renders_without_resolving_linked_images() {
        let input = br##"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="8">
            <rect width="8" height="8" fill="#ef2143"/>
            <image href="file:///not-a-theme.png" width="8" height="8"/>
        </svg>"##;
        let decoded = decode("theme.svg", input, 1024).unwrap();
        assert_eq!((decoded.width, decoded.height), (8, 8));
        assert_eq!(
            &decoded.frame(Duration::ZERO).1[..4],
            &[0x43, 0x21, 0xef, 0xff]
        );
        assert!(decode("theme.svg", input, 32).is_none());
    }

    #[test]
    fn gradient_keeps_css_colors_and_explicit_stops() {
        let art = gradient(&json!({
            "linear-gradient": "to right, red 0%, rgba(0, 255, 0, 1) 50%, blue 100%"
        }))
        .unwrap();
        let pixels = art.frame(Duration::ZERO).1;
        assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
        assert!(pixels[320 * 4 + 1] > 250);
        assert_eq!(&pixels[639 * 4..640 * 4], &[255, 0, 0, 255]);
        assert!(gradient(&json!({"linear-gradient": "red, url(https://example.com)"})).is_none());
    }
}
