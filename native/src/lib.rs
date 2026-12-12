use url::Url;
mod assets;
pub mod catalog;
mod content_scripts;
pub mod document;
pub mod extensions;
pub mod media;
mod page_policy;
mod pictures;
pub mod proxy;
pub mod secure_dns;
mod scripting;
pub mod sites;
pub mod styling;
pub mod tracker_block;

/// Lowercase hex SHA-256 digest using `ring`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    digest_hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

/// Streaming lowercase hex SHA-256 digest using `ring`.
pub fn sha256_reader_hex(reader: &mut impl std::io::Read) -> std::io::Result<String> {
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(digest_hex(ctx.finish().as_ref()))
}

fn digest_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// Resolve an address-bar entry or a link from the displayed document.
pub fn destination(input: &str, document: Option<&Url>) -> Result<Url, &'static str> {
    web_destination(input, document).and_then(|url| {
        (url.scheme() == "https")
            .then_some(url)
            .ok_or("Enter an HTTPS address.")
    })
}

/// Resolve an address for a browser tab. Bare hosts still use HTTPS.
pub fn web_destination(input: &str, document: Option<&Url>) -> Result<Url, &'static str> {
    let text = input.trim();
    if text.is_empty() || text.chars().any(char::is_control) || text.contains('\\') {
        return Err("Enter a valid web address.");
    }
    let parsed = if let Some(base) = document {
        base.join(text)
    } else if text.contains("://") {
        Url::parse(text)
    } else {
        Url::parse(&format!("https://{text}"))
    };
    let url = parsed.map_err(|_| "Invalid address.")?;
    if !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Enter an HTTP or HTTPS address without embedded credentials.");
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_policy_applies_after_resolution() {
        let base = destination("example.com/path/", None).unwrap();
        assert_eq!(
            destination("../page", Some(&base)).unwrap().as_str(),
            "https://example.com/page"
        );
        for unsafe_link in [
            "http://example.com",
            "file:///C:/Windows",
            "javascript:alert(1)",
            "//user:pass@example.com",
            "https://a\\b",
        ] {
            assert!(destination(unsafe_link, Some(&base)).is_err());
        }
    }
    #[test]
    fn browser_addresses_allow_explicit_http_and_keep_https_as_the_default() {
        assert_eq!(
            web_destination("http://localhost:9050/a", None)
                .unwrap()
                .scheme(),
            "http"
        );
        assert_eq!(
            web_destination("localhost:9050/a", None).unwrap().scheme(),
            "https"
        );
        assert!(web_destination("http://user:pass@example.com/", None).is_err());
    }
}
