use silentfox::{document::fetch, extensions::Addons};
use std::{io::Write, path::Path};
use url::Url;

#[test]
fn firefox_rules_apply_before_the_network_request() {
    let file = std::env::temp_dir().join(format!("silentfox-rules-{}.xpi", std::process::id()));
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&file).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    archive.start_file("manifest.json", options).unwrap();
    archive.write_all(br#"{"manifest_version":3,"name":"Test blocker","version":"1","permissions":["declarativeNetRequest"],"declarative_net_request":{"rule_resources":[{"id":"domains","enabled":true,"path":"rules.json"}]}}"#).unwrap();
    archive.start_file("rules.json", options).unwrap();
    archive.write_all(br#"[{"id":1,"action":{"type":"block"},"condition":{"requestDomains":["example.test"],"resourceTypes":["main_frame"]}}]"#).unwrap();
    drop(archive.finish().unwrap());
    let mut addons = Addons::default();
    addons.install(&file).unwrap();
    std::fs::remove_file(file).unwrap();
    assert!(!addons.blocked(&Url::parse("https://notexample.test/").unwrap()));
    assert!(
        matches!(fetch(Url::parse("https://sub.example.test/").unwrap(),&addons),Err(e) if e.contains("blocked"))
    );
}

#[test]
#[ignore = "requires Mozilla's Discogs manifest packaged as an XPI"]
fn mozilla_discogs_search_provider() {
    let mut addons = Addons::default();
    addons
        .install(Path::new(&std::env::var_os("SILENTFOX_TEST_XPI").unwrap()))
        .unwrap();
    assert_eq!(
        addons.address("disc a&b").unwrap().as_str(),
        "https://www.discogs.com/search/?q=a%26b"
    );
}

#[test]
#[ignore = "requires network"]
fn live_https_page() {
    let (_, page) = fetch(
        Url::parse("https://info.cern.ch/hypertext/WWW/TheProject.html").unwrap(),
        &Addons::default(),
    )
    .unwrap();
    assert!(page.blocks.iter().any(|b| b.text == "World Wide Web"));
    assert!(page.blocks.iter().any(|b| matches!(&b.style,silentfox::document::Style::Link(u) if u.as_str()=="https://info.cern.ch/hypertext/WWW/WhatIs.html")));
}
