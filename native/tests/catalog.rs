use cove_native::{
    catalog,
    document::{fetch, Style},
    extensions::Addons,
};
use url::Url;

#[test]
fn search_query_stays_on_mozilla() {
    let url = catalog::search_url("a&b #c", 2);
    assert_eq!(url.host_str(), Some("addons.mozilla.org"));
    assert_eq!(
        url.query_pairs().find(|(k, _)| k == "q").unwrap().1,
        "a&b #c"
    );
}

#[test]
#[ignore = "live AMO catalog and downloads"]
fn search_download_and_install_public_extension() {
    let mut engine = Addons::default();
    let (_, search) = fetch(catalog::search_url("borderify", 1), &engine).unwrap();
    assert!(search.catalog);
    assert!(search
        .blocks
        .iter()
        .any(|b| matches!(&b.style,Style::Link(url) if url.path().contains("/addon/"))));
    for (slug, works) in [("b-borderify", true), ("disconnect", false)] {
        let url = Url::parse(&format!(
            "https://addons.mozilla.org/en-US/firefox/addon/{slug}/"
        ))
        .unwrap();
        let (_, detail) = fetch(url, &engine).unwrap();
        let offer = detail.offer.as_deref().unwrap();
        let package = catalog::download(offer, &engine).unwrap();
        let result = engine.install(package.path());
        assert_eq!(result.is_ok(), works, "{slug}: {result:?}");
    }
}
