use silentfox::catalog;

#[test]
fn search_query_stays_on_mozilla() {
    let url = catalog::search_url("a&b #c", 2);
    assert_eq!(url.host_str(), Some("addons.mozilla.org"));
    assert_eq!(
        url.query_pairs().find(|(k, _)| k == "q").unwrap().1,
        "a&b #c"
    );
}
