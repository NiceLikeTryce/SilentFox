use cove_native::{
    document::{fetch, Style},
    extensions::Addons,
};
use url::Url;

#[test]
#[ignore = "live public websites"]
fn named_sites() {
    let mut addons = Addons::default();
    if let Some(dir) = std::env::var_os("COVE_FILTER_PACK") {
        addons.load_filter_pack(std::path::Path::new(&dir)).unwrap();
    }
    for s in [
        "https://www.youtube.com/",
        "https://www.youtube.com/results?search_query=big+buck+bunny",
        "https://www.mozilla.org/",
        "https://www.google.com/",
        "https://www.google.com/search?q=Mozilla",
    ] {
        let (_, page) = fetch(Url::parse(s).unwrap(), &addons).unwrap();
        let links = page
            .blocks
            .iter()
            .filter(|b| matches!(&b.style, Style::Link(_)))
            .count();
        let pictures = page.blocks.iter().filter(|b| b.picture.is_some()).count();
        println!(
            "search={} main={:?} images={pictures}",
            page.form.is_some(),
            page.main_start
        );
        match s {
            "https://www.youtube.com/" => {
                let search = page.form.as_ref().expect("YouTube search");
                assert_eq!(
                    search.submit("big buck bunny").as_str(),
                    "https://www.youtube.com/results?search_query=big+buck+bunny"
                );
            }
            "https://www.mozilla.org/" => {
                assert!(page
                    .blocks
                    .iter()
                    .any(|b| b.text.contains("Welcome to Mozilla")));
                assert!(page.main_start.is_some());
                assert!(pictures > 0);
            }
            "https://www.google.com/" => {
                assert!(page.form.is_some(), "Google search input missing");
            }
            _ if s.contains("youtube.com/results") => assert!(page
                .blocks
                .iter()
                .any(|b| matches!(&b.style,Style::Link(u) if u.path()=="/watch"))),
            _ => assert!(page.blocks.iter().all(|b| !b.text.contains("<meta "))),
        }
        println!(
            "{s} blocks={} links={links} first={:?}",
            page.blocks.len(),
            page.blocks
                .iter()
                .take(4)
                .map(|b| b.text.chars().take(64).collect::<String>())
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn native_search_respects_method_origin_and_csp() {
    let here = Url::parse("https://example.org/start").unwrap();
    let html = r#"<base href="/docs/"><form action="find"><input type="search" name="q"><input type="hidden" name="lang" value="en"></form>"#;
    let page = cove_native::document::render(html, &here);
    assert_eq!(
        page.form.unwrap().submit("x&y").as_str(),
        "https://example.org/docs/find?lang=en&q=x%26y"
    );
    for candidate in [
        html.replace("action=\"find\"", "method=\"post\""),
        html.replace("action=\"find\"", "action=\"https://other.test/\""),
        format!("<meta http-equiv='Content-Security-Policy' content=\"form-action 'none'\">{html}"),
    ] {
        assert!(cove_native::document::render(&candidate, &here)
            .form
            .is_none());
    }
}
