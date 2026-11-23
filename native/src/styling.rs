use scraper::ElementRef;
use simplecss::{AttributeOperator, DeclarationTokenizer, Element, PseudoClass, StyleSheet};

struct Node<'a>(ElementRef<'a>);
impl Element for Node<'_> {
    fn parent_element(&self) -> Option<Self> {
        self.0.parent().and_then(ElementRef::wrap).map(Self)
    }
    fn prev_sibling_element(&self) -> Option<Self> {
        self.0.prev_siblings().find_map(ElementRef::wrap).map(Self)
    }
    fn has_local_name(&self, name: &str) -> bool {
        self.0.value().name() == name
    }
    fn attribute_matches(&self, name: &str, op: AttributeOperator<'_>) -> bool {
        self.0.attr(name).is_some_and(|s| op.matches(s))
    }
    fn pseudo_class_matches(&self, p: PseudoClass<'_>) -> bool {
        match p {
            PseudoClass::FirstChild => self.prev_sibling_element().is_none(),
            PseudoClass::Link => self.0.value().name() == "a" && self.0.attr("href").is_some(),
            _ => false,
        }
    }
}
#[derive(Default, Copy, Clone, PartialEq)]
pub struct Paint {
    pub color: Option<u32>,
    pub background: Option<u32>,
    pub alignment: Alignment,
    pub bold: bool,
}
#[derive(Default, Copy, Clone, PartialEq)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
}
pub(crate) fn color(s: &str) -> Option<u32> {
    let hex = match s.trim() {
        "red" => "ff0000",
        "blue" => "0000ff",
        "green" => "008000",
        "black" => "000000",
        "white" => "ffffff",
        "gray" | "grey" => "808080",
        other => other.strip_prefix('#')?,
    };
    if !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let rgb = match hex.len() {
        6 => u32::from_str_radix(hex, 16).ok()?,
        3 => {
            let n = u32::from_str_radix(hex, 16).ok()?;
            ((n & 0xf00) << 8 | (n & 0xf0) << 4 | n & 15) * 17
        }
        _ => return None,
    };
    Some((rgb & 255) << 16 | rgb & 0xff00 | rgb >> 16)
}
pub fn brightness(color: u32) -> i32 {
    (((color & 255) * 299 + ((color >> 8) & 255) * 587 + ((color >> 16) & 255) * 114) / 1000) as i32
}
pub fn compute(
    sheet: &StyleSheet<'_>,
    el: ElementRef<'_>,
    mut paint: Paint,
    inline: bool,
) -> (Paint, bool) {
    let mut hidden = false;
    let mut important = [false; 5];
    let mut apply = |d: &simplecss::Declaration<'_>| {
        let i = match d.name {
            "color" => 0,
            "font-weight" => 1,
            "display" => 2,
            "background-color" | "background" => 3,
            "text-align" => 4,
            _ => return,
        };
        if important[i] && !d.important {
            return;
        }
        match i {
            0 => {
                if let Some(c) = color(d.value) {
                    paint.color = Some(c)
                } else {
                    return;
                }
            }
            1 => match d.value {
                "bold" | "700" | "800" | "900" => paint.bold = true,
                "normal" | "400" => paint.bold = false,
                _ => return,
            },
            2 => hidden = d.value == "none",
            3 => {
                if let Some(c) = color(d.value) {
                    paint.background = Some(c)
                } else {
                    return;
                }
            }
            _ => {
                paint.alignment = match d.value {
                    "left" | "start" => Alignment::Left,
                    "center" => Alignment::Center,
                    "right" | "end" => Alignment::Right,
                    _ => return,
                }
            }
        }
        important[i] = d.important;
    };
    for rule in sheet.rules.iter().take(256) {
        if rule.selector.matches(&Node(el)) {
            for d in &rule.declarations {
                apply(d)
            }
        }
    }
    for d in DeclarationTokenizer::from(if inline {
        el.attr("style").unwrap_or("")
    } else {
        ""
    }) {
        apply(&d)
    }
    (paint, hidden)
}
