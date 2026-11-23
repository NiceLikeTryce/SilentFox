use cove_native::document::render;
use url::Url;

#[test]
fn video_links_require_a_valid_public_watch_address() {
    use cove_native::media::watch_url;
    for bad in [
        "https://youtube.com.fake.org/watch?v=aqz-KE-bpKQ",
        "https://youtube.com:999/watch?v=aqz-KE-bpKQ",
        "https://youtu.be/foo/bar",
    ] {
        assert!(watch_url(&Url::parse(bad).unwrap()).is_none());
    }
    assert_eq!(
        watch_url(&Url::parse("https://youtu.be/aqz-KE-bpKQ?tracking=x").unwrap())
            .unwrap()
            .as_str(),
        "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
    );
}

#[test]
#[ignore = "requires the real uBlock Origin Firefox XPI"]
fn real_ublock_hosts_import() {
    let mut addons = cove_native::extensions::Addons::default();
    let msg = addons
        .install(std::path::Path::new(
            &std::env::var_os("COVE_UBO_XPI").unwrap(),
        ))
        .unwrap();
    assert!(msg.contains("Peter Lowe"));
    let dom = scraper::Html::parse_document("<p class=ADBox>ad</p><p>article</p>");
    assert_eq!(
        addons
            .hidden_nodes(&Url::parse("https://example.org").unwrap(), &dom)
            .len(),
        1
    );
    assert!(addons.blocked(&Url::parse("https://101com.com/").unwrap()));
    assert!(!addons.blocked(&Url::parse("https://not101com.com/").unwrap()));
}

#[test]
#[ignore = "requires the staged community filter downloads"]
fn installed_filter_pack_adds_cosmetic_and_network_rules() {
    let folder = std::path::PathBuf::from(std::env::var_os("COVE_FILTER_PACK").unwrap());
    let mut base = cove_native::extensions::Addons::default();
    base.install(&folder.join("ublock-origin.xpi")).unwrap();
    let mut configured = base.clone();
    configured.load_filter_pack(&folder).unwrap();

    let badware = Url::parse("https://vlc.de/").unwrap();
    assert!(!base.blocked(&badware));
    assert!(configured.blocked(&badware));

    let fixture = scraper::Html::parse_document("<div id=COOKIEHINWEIS>notice</div><p>article</p>");
    let fixture_url = Url::parse("https://example.org/").unwrap();
    assert!(base.hidden_nodes(&fixture_url, &fixture).is_empty());
    assert_eq!(configured.hidden_nodes(&fixture_url, &fixture).len(), 1);

    configured
        .install(&folder.join("ublock-origin.xpi"))
        .unwrap();
    assert!(configured.blocked(&badware));
    let cern = Url::parse("https://info.cern.ch/hypertext/WWW/TheProject.html").unwrap();
    assert!(cove_native::document::fetch(cern, &configured).is_ok());
}

#[test]
fn inline_script_updates_dom_and_style_cascades() {
    let page = render(
        r#"<style>main p {color: #00ff00} .hide{display:none} #result { color:#123456; font-weight:bold }</style>
    <main><p class=hide>secret</p><p id=result>initial</p></main>
    <script>document.querySelector('#result').textContent = [2,3,4].map(n=>n*n).join(', ')</script>"#,
        &Url::parse("https://test.invalid").unwrap(),
    );
    assert_eq!(page.blocks.len(), 1);
    assert_eq!(page.blocks[0].text, "4, 9, 16");
    assert_eq!(page.blocks[0].paint.color, Some(0x563412));
    assert!(page.blocks[0].paint.bold);
}
#[test]
fn csp_and_endless_scripts_leave_document_readable() {
    for html in ["<meta http-equiv='Content-Security-Policy' content=\"script-src 'none'\"><p id=x>safe</p><script>document.getElementById('x').textContent='unsafe'</script>",
    "<p id=x>safe</p><script>while(true){}</script>"] {
        assert_eq!(render(html,&Url::parse("https://test.invalid").unwrap()).blocks[0].text,"safe");
    }
}
