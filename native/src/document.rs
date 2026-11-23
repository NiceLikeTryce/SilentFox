use crate::{destination, extensions::Addons};
use ego_tree::iter::Edge;
use scraper::{Html, Node, Selector};
use std::time::Duration;
use url::Url;

#[derive(Clone, Default, PartialEq)]
pub enum Style {
    Heading,
    Link(std::sync::Arc<Url>),
    #[default]
    Text,
}
#[derive(Default)]
pub struct Block {
    pub text: String,
    pub style: Style,
}
#[derive(Default)]
pub struct Page {
    pub blocks: Vec<Block>,
}
impl Page {
    pub fn message(text: &str) -> Self {
        Self {
            blocks: vec![Block {
                text: text.into(),
                style: Style::Text,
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
        });
    }
    block.text.clear();
}

pub fn render(html: &str, url: &Url) -> Page {
    let dom = Html::parse_document(html);
    let body = dom
        .select(&Selector::parse("body").unwrap())
        .next()
        .unwrap_or_else(|| dom.root_element());
    let mut page = Page::default();
    let mut block = Block::default();
    let mut parents = Vec::new();
    let mut skipped = 0;
    for edge in body.traverse() {
        if page.blocks.len() >= 4096 {
            page.blocks.push(Block {
                text: "Page display limit reached.".into(),
                style: Style::Text,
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
                        if matches!(
                            tag,
                            "script" | "style" | "iframe" | "template" | "svg" | "canvas" | "head"
                        ) || e.attr("hidden").is_some()
                        {
                            skipped = 1;
                            continue;
                        }
                        let boundary = matches!(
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
                        parents.push((boundary, block.style.clone()));
                        if boundary {
                            flush(&mut page, &mut block);
                        }
                        match tag {
                            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => block.style = Style::Heading,
                            "a" => {
                                if let Some(link) =
                                    e.attr("href").and_then(|s| destination(s, Some(url)).ok())
                                {
                                    block.style = Style::Link(link.into());
                                }
                            }
                            "li" => block.text.push_str("• "),
                            "img" => {
                                if let Some(alt) = e.attr("alt") {
                                    block.text.push_str(alt);
                                }
                            }
                            _ => {}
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
                    if let Some((boundary, style)) = parents.pop() {
                        if boundary {
                            flush(&mut page, &mut block);
                        }
                        block.style = style;
                    }
                }
            }
        }
    }
    flush(&mut page, &mut block);
    if page.blocks.is_empty() {
        return Page::message("This page has no readable static text.");
    }
    page
}

pub fn fetch(mut url: Url, addons: &Addons) -> Result<(Url, Page), String> {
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
        let mut response = agent
            .get(&url[..url::Position::AfterQuery])
            .header("Accept", "text/html, text/plain")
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
                });
                return Ok((url, page));
            }
            url = next;
            continue;
        }
        let mime = response
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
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
        let bytes = response
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()
            .map_err(|e| e.to_string())?;
        let content = String::from_utf8_lossy(&bytes);
        let page = if mime == "text/plain" {
            Page::message(&content)
        } else {
            render(&content, &url)
        };
        return Ok((url, page));
    }
    Err("Too many redirects.".into())
}

#[cfg(test)]
mod tests {
    use super::*;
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
