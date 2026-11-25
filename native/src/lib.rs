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
mod scripting;
pub mod sites;
pub mod styling;

/// Resolve an address-bar entry or a link from the displayed document.
pub fn destination(input: &str, document: Option<&Url>) -> Result<Url, &'static str> {
    let text = input.trim();
    if text.is_empty() || text.chars().any(char::is_control) || text.contains('\\') {
        return Err("Enter a valid HTTPS address.");
    }
    let parsed = if let Some(base) = document {
        base.join(text)
    } else if text.contains("://") {
        Url::parse(text)
    } else {
        Url::parse(&format!("https://{text}"))
    };
    let url = parsed.map_err(|_| "Invalid address.")?;
    if url.scheme() != "https"
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("Only HTTPS addresses without embedded credentials are allowed.");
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
}
