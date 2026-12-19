use silentfox::extensions::Addons;
use std::io::Write;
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
    assert!(addons.blocked(&Url::parse("https://sub.example.test/").unwrap()));
}
