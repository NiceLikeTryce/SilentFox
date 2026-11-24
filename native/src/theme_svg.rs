use roxmltree::{Document, Node, ParsingOptions};
use std::{collections::BTreeMap, ops::Range};

enum Values {
    Numbers(Vec<Vec<f32>>, String),
    Colors(Vec<[u8; 4]>),
}
struct Animation {
    attribute: String,
    place: Range<usize>,
    transform: Option<String>,
    begin: f32,
    duration: f32,
    repeats: Option<f32>,
    freeze: bool,
    discrete: bool,
    key_times: Vec<f32>,
    values: Values,
}

pub struct Timeline<'a> {
    text: &'a str,
    animations: Vec<Animation>,
    pub duration: f32,
    pub looping: bool,
}
impl<'a> Timeline<'a> {
    pub fn read(text: &'a str) -> Option<Self> {
        let doc = Document::parse_with_options(
            text,
            ParsingOptions {
                nodes_limit: 12_000,
                ..Default::default()
            },
        )
        .ok()?;
        const SVG: &str = "http://www.w3.org/2000/svg";
        let animations: Vec<_> = doc
            .descendants()
            .filter(|node| node.tag_name().namespace().is_none_or(|name| name == SVG))
            .filter(|node| {
                node.is_element()
                    && matches!(node.tag_name().name(), "animate" | "animateTransform")
            })
            .filter_map(|node| Animation::read(text, &doc, node))
            .take(24)
            .collect();
        if animations.is_empty() {
            return None;
        }
        let looping = animations
            .iter()
            .any(|animation| animation.repeats.is_none());
        let duration = animations
            .iter()
            .map(|animation| {
                animation.begin + animation.duration * animation.repeats.unwrap_or(1.0)
            })
            .fold(0.0, f32::max)
            .clamp(0.05, 12.0);
        Some(Self {
            text,
            animations,
            duration,
            looping,
        })
    }
    pub fn render_at(&self, time: f32) -> String {
        let mut edits = BTreeMap::new();
        for animation in &self.animations {
            if let Some(value) = animation.value_at(time) {
                edits.insert(
                    (
                        animation.place.start,
                        animation.place.end,
                        animation.attribute.as_str(),
                    ),
                    value,
                );
            }
        }
        let mut text = self.text.to_owned();
        for ((start, end, _), value) in edits.into_iter().rev() {
            text.replace_range(start..end, &value);
        }
        text
    }
}

fn seconds(text: &str) -> Option<f32> {
    let (number, scale) = text
        .trim()
        .strip_suffix("ms")
        .map(|x| (x, 0.001))
        .or_else(|| text.trim().strip_suffix('s').map(|x| (x, 1.0)))
        .unwrap_or((text.trim(), 1.0));
    let value = number.parse::<f32>().ok()? * scale;
    (value.is_finite() && value >= 0.0 && value <= 60.0).then_some(value)
}

impl Animation {
    fn read(text: &str, doc: &Document<'_>, node: Node<'_, '_>) -> Option<Self> {
        let linked = node
            .attribute("href")
            .or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")));
        let target = if let Some(linked) = linked {
            let id = linked.strip_prefix('#')?;
            doc.descendants()
                .find(|candidate| candidate.attribute("id") == Some(id))?
        } else {
            node.parent_element()?
        };
        let attribute = node.attribute("attributeName")?;
        if !matches!(
            attribute,
            "x" | "y"
                | "x1"
                | "x2"
                | "y1"
                | "y2"
                | "cx"
                | "cy"
                | "r"
                | "rx"
                | "ry"
                | "width"
                | "height"
                | "opacity"
                | "fill-opacity"
                | "stroke-opacity"
                | "stroke-width"
                | "stroke-dashoffset"
                | "fill"
                | "stroke"
                | "stop-color"
                | "stop-opacity"
                | "transform"
                | "points"
        ) {
            return None;
        }
        let duration = seconds(node.attribute("dur")?)?;
        if duration <= 0.0 {
            return None;
        }
        let begin = seconds(node.attribute("begin").unwrap_or("0"))?;
        let repeats = match node.attribute("repeatCount") {
            Some("indefinite") => None,
            Some(value) => {
                let repeat = value.parse::<f32>().ok()?;
                if !repeat.is_finite() || repeat <= 0.0 {
                    return None;
                }
                Some(repeat)
            }
            None => Some(1.0),
        };
        let transform = if attribute == "transform" {
            let kind = node.attribute("type")?;
            if !matches!(kind, "translate" | "rotate" | "scale" | "skewX" | "skewY") {
                return None;
            }
            Some(kind)
        } else {
            None
        };
        let base = target.attribute(attribute);
        let raw: Vec<_> = match node.attribute("values") {
            Some(list) => list.split(';').map(str::trim).take(33).collect(),
            None => vec![
                node.attribute("from").or(base).unwrap_or("0"),
                node.attribute("to")?,
            ],
        };
        if !(2..=32).contains(&raw.len()) {
            return None;
        }
        let values = if matches!(attribute, "fill" | "stroke" | "stop-color") {
            Values::Colors(
                raw.iter()
                    .map(|value| {
                        csscolorparser::parse(value)
                            .ok()
                            .map(|color| color.to_rgba8())
                    })
                    .collect::<Option<Vec<_>>>()?,
            )
        } else {
            let mut unit = "";
            let mut frames = Vec::new();
            for value in &raw {
                let (value, suffix) = if let Some(value) = value.strip_suffix('%') {
                    (value, "%")
                } else if let Some(value) = value.strip_suffix("px") {
                    (value, "px")
                } else {
                    (*value, "")
                };
                if frames.is_empty() {
                    unit = suffix;
                } else if unit != suffix {
                    return None;
                }
                let values = value
                    .split(|c: char| c == ',' || c.is_ascii_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(str::parse::<f32>)
                    .collect::<Result<Vec<_>, _>>()
                    .ok()?;
                if values.is_empty()
                    || values.len() > 128
                    || values
                        .iter()
                        .any(|n| !n.is_finite() || n.abs() > 1_000_000.0)
                {
                    return None;
                }
                if frames
                    .first()
                    .is_some_and(|first: &Vec<f32>| first.len() != values.len())
                {
                    return None;
                }
                frames.push(values);
            }
            Values::Numbers(frames, unit.to_owned())
        };
        let discrete = node.attribute("calcMode") == Some("discrete");
        let key_times = if let Some(times) = node.attribute("keyTimes") {
            let times = times
                .split(';')
                .map(str::trim)
                .map(str::parse::<f32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            if times.len() != raw.len()
                || times[0] != 0.0
                || times
                    .iter()
                    .any(|t| !t.is_finite() || !(0.0..=1.0).contains(t))
                || times.windows(2).any(|pair| pair[0] >= pair[1])
                || !discrete && times[times.len() - 1] != 1.0
            {
                return None;
            }
            times
        } else {
            let count = (raw.len() - usize::from(!discrete)) as f32;
            (0..raw.len()).map(|index| index as f32 / count).collect()
        };
        let place = if let Some(attr) = target.attribute_node(attribute) {
            attr.range_value()
        } else {
            let start = target.range().start + 1;
            let end = start
                + text
                    .get(start..)?
                    .find(|c: char| c.is_ascii_whitespace() || matches!(c, '>' | '/'))?;
            end..end
        };
        Some(Self {
            attribute: attribute.to_owned(),
            place,
            transform: transform.map(str::to_owned),
            begin,
            duration,
            repeats,
            freeze: node.attribute("fill") == Some("freeze"),
            discrete,
            key_times,
            values,
        })
    }

    fn value_at(&self, time: f32) -> Option<String> {
        let elapsed = time - self.begin;
        if elapsed < 0.0 {
            return None;
        }
        let position = match self.repeats {
            Some(repeat) if elapsed >= self.duration * repeat => {
                if !self.freeze {
                    return None;
                }
                if repeat.fract() == 0.0 {
                    1.0
                } else {
                    repeat.fract()
                }
            }
            _ => elapsed.rem_euclid(self.duration) / self.duration,
        };
        let left = self
            .key_times
            .partition_point(|time| *time <= position)
            .saturating_sub(1);
        let right = (left + 1).min(self.key_times.len() - 1);
        let progress = if self.discrete || left == right {
            0.0
        } else {
            (position - self.key_times[left]) / (self.key_times[right] - self.key_times[left])
        };
        let lerp = |a: f32, b: f32| a + (b - a) * progress;
        let value = match &self.values {
            Values::Numbers(values, suffix) => values[left]
                .iter()
                .zip(&values[right])
                .map(|(a, b)| format!("{:.4}{suffix}", lerp(*a, *b)))
                .collect::<Vec<_>>()
                .join(" "),
            Values::Colors(values) => {
                let pixel = |index: usize| {
                    lerp(values[left][index] as f32, values[right][index] as f32).round() as u8
                };
                format!(
                    "#{:02x}{:02x}{:02x}{:02x}",
                    pixel(0),
                    pixel(1),
                    pixel(2),
                    pixel(3)
                )
            }
        };
        let value = if let Some(transform) = &self.transform {
            format!("{transform}({value})")
        } else {
            value
        };
        Some(if self.place.is_empty() {
            format!(" {}=\"{value}\"", self.attribute)
        } else {
            value
        })
    }
}
