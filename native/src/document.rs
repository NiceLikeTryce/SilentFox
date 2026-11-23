use crate::{destination, extensions::Addons};
use ego_tree::iter::Edge;
use scraper::{Html, Node, Selector};
use std::time::Duration;
use url::Url;

#[derive(Clone, Default, PartialEq)]
pub enum Style {
    Heading,
    Link(std::sync::Arc<Url>),
    Play(std::sync::Arc<Url>),
    #[default]
    Text,
}
#[derive(Default)]
pub struct Block {
    pub picture: Option<crate::pictures::Picture>,
    pub text: String,
    pub style: Style,
    pub paint: crate::styling::Paint,
}
#[derive(Default)]
pub struct Page {
    pub background: Option<u32>,
    pub form: Option<crate::sites::SearchForm>,
    pub main_start: Option<usize>,
    pub offer: Option<std::sync::Arc<crate::catalog::Offer>>,
    pub catalog: bool,
    pub blocks: Vec<Block>,
    pub border: Option<(i32, u32)>,
}
impl Page {
    pub fn message(text: &str) -> Self {
        Self {
            background: None,
            form: None,
            main_start: None,
            catalog: false,
            offer: None,
            border: None,
            blocks: vec![Block {
                text: text.into(),
                style: Style::Text,
                ..Default::default()
            }],
        }
    }
}

fn flush(page: &mut Page, block: &mut Block) {
    let text = block.text.split_whitespace().collect::<Vec<_>>().join(" ");
    if !text.is_empty() {
        page.blocks.push(Block {
            text,
            style: block.style.clone(),
            paint: block.paint,
            picture: None,
        });
    }
    block.text.clear();
}

pub fn render(html: &str, url: &Url) -> Page {
    render_page(
        html,
        url,
        Default::default(),
        &Addons::default(),
        None,
        false,
    )
}
fn render_page(
    html: &str,
    url: &Url,
    mut policy: crate::page_policy::PagePolicy,
    addons: &Addons,
    asset_agent: Option<&ureq::Agent>,
    external_scripts: bool,
) -> Page {
    let dom = Html::parse_document(html);
    for e in dom.select(&Selector::parse("meta[http-equiv]").unwrap()) {
        if e.attr("http-equiv")
            .is_some_and(|s| s.trim().eq_ignore_ascii_case("content-security-policy"))
        {
            policy = policy.restrict(e.attr("content").unwrap_or(""))
        }
    }
    if let Some(mut page) =
        crate::sites::youtube(&dom, url).or_else(|| crate::sites::google(&dom, url))
    {
        if !policy.forms {
            page.form = None;
        }
        return page;
    }
    let base = crate::sites::base_url(&dom, url);
    let hidden_nodes = addons.hidden_nodes(url, &dom);
    let allow_inline = policy.scripts;
    let assets = asset_agent
        .map(|a| {
            crate::assets::load(
                &dom,
                url,
                addons,
                a,
                policy.styles,
                policy.scripts && external_scripts,
            )
        })
        .unwrap_or_default();
    let mut updates = if allow_inline {
        crate::scripting::changes(&dom, &assets)
    } else {
        Default::default()
    };
    let mut sheet = simplecss::StyleSheet::new();
    let mut css_bytes = 0;
    for el in dom.select(&Selector::parse("style:not([media]),link[href]").unwrap()) {
        for s in el
            .text()
            .filter(|_| policy.inline_style)
            .chain(assets.get(&el.id()).map(String::as_str))
        {
            css_bytes += s.len();
            if css_bytes <= 524288 && sheet.rules.len() < 1024 {
                sheet.parse_more(s);
            }
        }
    }
    let mut border = None;
    if allow_inline {
        for content in addons.content_for(url) {
            for css in &content.css {
                if sheet.rules.len() < 256 && css.len() <= 32768 {
                    sheet.parse_more(css);
                }
            }
            let (edits, style) = crate::scripting::evaluate(&dom, &content.js, &updates);
            updates.extend(edits);
            if let Some(style) = style {
                let mut tokens = style.split_whitespace();
                if let (Some(px), Some("solid"), Some(color), None) =
                    (tokens.next(), tokens.next(), tokens.next(), tokens.next())
                {
                    if let (Some(width), Some(rgb)) = (
                        px.strip_suffix("px")
                            .and_then(|n| n.parse::<i32>().ok())
                            .filter(|n| (1..=32).contains(n)),
                        crate::styling::color(color),
                    ) {
                        border = Some((width, rgb))
                    }
                }
            }
        }
    }
    let body = dom
        .select(&Selector::parse("body").unwrap())
        .next()
        .unwrap_or_else(|| dom.root_element());
    let mut page = Page::default();
    if policy.forms {
        page.form = crate::sites::search_form(&dom, url, &base);
    }
    page.border = border;
    let (root_paint, _) = crate::styling::compute(
        &sheet,
        dom.root_element(),
        Default::default(),
        policy.attributes,
    );
    let (body_paint, _) = crate::styling::compute(&sheet, body, root_paint, policy.attributes);
    page.background = body_paint.background.or_else(|| {
        body_paint
            .color
            .filter(|&c| crate::styling::brightness(c) < 90)
            .map(|_| 0xffffff)
    });
    let mut block = Block {
        paint: root_paint,
        ..Default::default()
    };
    let mut parents = Vec::new();
    let mut skipped = 0;
    let mut pictures = crate::pictures::Pictures::new(asset_agent.filter(|_| policy.images));
    for edge in body.traverse() {
        if page.blocks.len() >= 4096 {
            page.blocks.push(Block {
                text: "Page display limit reached.".into(),
                style: Style::Text,
                ..Default::default()
            });
            break;
        }
        match edge {
            Edge::Open(n) => {
                if skipped > 0 {
                    skipped += 1;
                    continue;
                }
                match n.value() {
                    Node::Element(e) => {
                        let tag = e.name();
                        if (tag == "main" || e.attr("role") == Some("main"))
                            && page.main_start.is_none()
                            && page.blocks.len() > 12
                        {
                            flush(&mut page, &mut block);
                            page.main_start = Some(page.blocks.len());
                        }
                        if matches!(
                            tag,
                            "script"
                                | "style"
                                | "iframe"
                                | "template"
                                | "svg"
                                | "canvas"
                                | "head"
                                | "noscript"
                        ) || e.attr("hidden").is_some()
                            || hidden_nodes.contains(&n.id())
                        {
                            skipped = 1;
                            continue;
                        }
                        let (paint, hidden) = crate::styling::compute(
                            &sheet,
                            scraper::ElementRef::wrap(n).unwrap(),
                            block.paint,
                            policy.attributes,
                        );
                        if hidden {
                            skipped = 1;
                            continue;
                        }
                        let boundary = paint != block.paint
                            || matches!(
                                tag,
                                "p" | "div"
                                    | "section"
                                    | "article"
                                    | "li"
                                    | "tr"
                                    | "br"
                                    | "pre"
                                    | "blockquote"
                                    | "h1"
                                    | "h2"
                                    | "h3"
                                    | "h4"
                                    | "h5"
                                    | "h6"
                                    | "a"
                            );
                        parents.push((boundary, block.style.clone(), block.paint));
                        if boundary {
                            flush(&mut page, &mut block);
                        }
                        block.paint = paint;
                        match tag {
                            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => block.style = Style::Heading,
                            "a" => {
                                if let Some(link) = e
                                    .attr("href")
                                    .and_then(|s| destination(s, Some(&base)).ok())
                                {
                                    block.style = Style::Link(link.into());
                                }
                            }
                            "li" => block.text.push_str("• "),
                            "img" => {
                                if let Some(pic) = pictures.load(
                                    scraper::ElementRef::wrap(n).unwrap(),
                                    &base,
                                    url,
                                    addons,
                                    paint.background.or(page.background).unwrap_or(0x242424),
                                ) {
                                    flush(&mut page, &mut block);
                                    page.blocks.push(Block {
                                        picture: Some(pic),
                                        style: block.style.clone(),
                                        paint,
                                        text: e.attr("alt").unwrap_or("").into(),
                                    });
                                } else if let Some(alt) = e.attr("alt") {
                                    block.text.push_str(alt);
                                }
                            }
                            _ => {}
                        }
                        if let Some(text) = e.attr("id").and_then(|id| updates.remove(id)) {
                            block.text.push_str(&text);
                            if boundary {
                                flush(&mut page, &mut block);
                            }
                            let (_, style, paint) = parents.pop().unwrap();
                            block.style = style;
                            block.paint = paint;
                            skipped = 1;
                        }
                    }
                    Node::Text(t) => block.text.push_str(&t.text),
                    _ => {}
                }
            }
            Edge::Close(n) => {
                if skipped > 0 {
                    skipped -= 1;
                    continue;
                }
                if n.value().is_element() {
                    if let Some((boundary, style, paint)) = parents.pop() {
                        if boundary {
                            flush(&mut page, &mut block);
                        }
                        block.style = style;
                        block.paint = paint;
                    }
                }
            }
        }
    }
    flush(&mut page, &mut block);
    if page.blocks.is_empty() {
        page.blocks.push(Block {
            text: page
                .form
                .as_ref()
                .map(|f| f.prompt.clone())
                .unwrap_or_else(|| "This page has no readable static text.".into()),
            ..Default::default()
        });
    }
    page
}

pub fn fetch(url: Url, addons: &Addons) -> Result<(Url, Page), String> {
    fetch_with_assets(url, addons, false)
}
pub fn fetch_with_assets(
    mut url: Url,
    addons: &Addons,
    load_assets: bool,
) -> Result<(Url, Page), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into();
    for _ in 0..6 {
        if addons.blocked(&url) {
            return Err("A Firefox extension blocked this destination.".into());
        }
        if let Some(result) = crate::catalog::page(&url, &agent, addons) {
            return result.map(|page| (url, page));
        }
        if let Some(watch) = crate::media::watch_url(&url) {
            let mut page = Page::message(
                "Playback connects to YouTube and its video CDN using the local media helpers.",
            );
            page.blocks.push(Block {
                text: "Play YouTube video".into(),
                style: Style::Play(watch.into()),
                ..Default::default()
            });
            return Ok((url, page));
        }
        let mut response = agent
            .get(&url[..url::Position::AfterQuery])
            .header("Accept", "text/html, text/plain")
            .header("Accept-Language", "en-US,en;q=0.8")
            .call()
            .map_err(|e| e.to_string())?;
        if response.status().is_redirection() {
            let location = response
                .headers()
                .get("Location")
                .and_then(|v| v.to_str().ok())
                .ok_or("Missing redirect address.")?;
            let next = destination(location, Some(&url))?;
            if next.origin() != url.origin() {
                let mut page = Page::message(
                    "This site redirects to another origin. Select the address to continue.",
                );
                page.blocks.push(Block {
                    text: next.to_string(),
                    style: Style::Link(next.into()),
                    ..Default::default()
                });
                return Ok((url, page));
            }
            url = next;
            continue;
        }
        let content_type = response
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let mime = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !matches!(
            mime.as_str(),
            "text/html" | "text/plain" | "application/xhtml+xml"
        ) {
            return Err(format!("Unsupported page type: {mime}"));
        }
        let policy = response
            .headers()
            .get_all("Content-Security-Policy")
            .iter()
            .fold(crate::page_policy::PagePolicy::default(), |p, v| {
                p.restrict(
                    v.to_str()
                        .unwrap_or("default-src 'none';form-action 'none'"),
                )
            });
        let bytes = response
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let encoding = content_type
            .split(';')
            .skip(1)
            .filter_map(|s| s.trim().split_once('='))
            .find(|(k, _)| k.trim().eq_ignore_ascii_case("charset"))
            .and_then(|(_, v)| {
                encoding_rs::Encoding::for_label(v.trim().trim_matches('"').as_bytes())
            })
            .unwrap_or(encoding_rs::UTF_8);
        let (content, _, _) = encoding.decode(&bytes);
        let page = if mime == "text/plain" {
            Page::message(&content)
        } else {
            render_page(&content, &url, policy, addons, Some(&agent), load_assets)
        };
        return Ok((url, page));
    }
    Err("Too many redirects.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires Mozilla's Borderify XPI"]
    fn unmodified_firefox_content_script_sets_border_on_matching_origins() {
        let mut addons = Addons::default();
        addons
            .install(std::path::Path::new(
                &std::env::var_os("COVE_BORDERIFY").unwrap(),
            ))
            .unwrap();
        for (url, expected) in [
            ("https://www.mozilla.org/", Some((5, 255))),
            ("https://other.invalid/", None),
            ("https://addons.mozilla.org/", None),
        ] {
            let page = render_page(
                "<p>Test</p>",
                &Url::parse(url).unwrap(),
                Default::default(),
                &addons,
                None,
                false,
            );
            assert_eq!(page.border, expected);
        }
    }
    #[test]
    fn render_only_visible_content_and_safe_links() {
        let u = Url::parse("https://example.org/a/").unwrap();
        let p=render("<h1>Title</h1><p>Hello <b>there</b></p><script>LEAK</script><div hidden>x</div><a href='../b'>Next</a>",&u);
        assert_eq!(
            p.blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(),
            ["Title", "Hello there", "Next"]
        );
        assert!(matches!(&p.blocks[2].style,Style::Link(u) if u.as_str()=="https://example.org/b"));
    }
}
