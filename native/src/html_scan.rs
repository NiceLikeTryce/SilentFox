//! Zero-dependency, lightweight HTML metadata & bookmark tag scanner.

pub fn decode_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        if let Some(semi) = rest.find(';').filter(|&i| i <= 10) {
            let ent = &rest[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" | "#39" | "#x27" => Some('\''),
                "nbsp" => Some(' '),
                s if s.starts_with("#x") || s.starts_with("#X") => {
                    u32::from_str_radix(&s[2..], 16).ok().and_then(char::from_u32)
                }
                s if s.starts_with('#') => s[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &rest[semi + 1..];
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}

pub fn head_slice(html: &str) -> &str {
    let low = html.to_ascii_lowercase();
    if let Some(end) = low.find("</head>") {
        &html[..end]
    } else if let Some(body) = low.find("<body") {
        &html[..body]
    } else {
        let cap = html.len().min(32 * 1024);
        let mut end = cap;
        while end > 0 && !html.is_char_boundary(end) {
            end -= 1;
        }
        &html[..end]
    }
}

pub fn extract_title(html: &str) -> Option<String> {
    let head = head_slice(html);
    let low = head.to_ascii_lowercase();
    let open = low.find("<title")?;
    let after = open + low[open..].find('>')? + 1;
    let close = low[after..].find("</title>")?;
    let raw = decode_entities(head[after..after + close].trim());
    let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    (!cleaned.is_empty()).then_some(cleaned)
}

pub fn attr_value(tag: &str, name: &str) -> Option<String> {
    let bytes = tag.as_bytes();
    let target = name.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i] != b' ' && bytes[i] != b'\t' && bytes[i] != b'\n' && bytes[i] != b'\r' {
        i += 1;
    }
    while i < bytes.len() {
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'/') {
            i += 1;
        }
        let start = i;
        while i < bytes.len() && !matches!(bytes[i], b'=' | b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/') {
            i += 1;
        }
        let attr_name = &bytes[start..i];
        while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
            i += 1;
        }
        let mut val_slice = None;
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r') {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let vs = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                val_slice = Some(&tag[vs..i]);
                if i < bytes.len() {
                    i += 1;
                }
            } else {
                let vs = i;
                while i < bytes.len() && !matches!(bytes[i], b' ' | b'\t' | b'\n' | b'\r' | b'>') {
                    i += 1;
                }
                val_slice = Some(&tag[vs..i]);
            }
        }
        if attr_name.len() == target.len()
            && attr_name.iter().zip(target).all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return val_slice.map(decode_entities);
        }
    }
    None
}

pub fn iter_tags<'a>(html: &'a str, tag_name: &'a str) -> Vec<&'a str> {
    let mut out = Vec::new();
    let bytes = html.as_bytes();
    let target = tag_name.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let start = i + 1;
            if start + target.len() <= bytes.len()
                && bytes[start..start + target.len()]
                    .iter()
                    .zip(target)
                    .all(|(a, b)| a.eq_ignore_ascii_case(b))
            {
                let next = bytes.get(start + target.len()).copied();
                if matches!(next, Some(b' ' | b'\t' | b'\n' | b'\r' | b'>' | b'/')) {
                    let mut j = start + target.len();
                    let mut quote = 0u8;
                    while j < bytes.len() {
                        let b = bytes[j];
                        if quote != 0 {
                            if b == quote {
                                quote = 0;
                            }
                        } else if b == b'"' || b == b'\'' {
                            quote = b;
                        } else if b == b'>' {
                            out.push(&html[start..j]);
                            i = j;
                            break;
                        }
                        j += 1;
                    }
                }
            }
        }
        i += 1;
    }
    out
}

pub enum BookmarkToken {
    FolderHeading(String),
    ListOpen,
    ListClose,
    Link {
        href: String,
        tags: String,
        title: String,
    },
}

pub fn scan_netscape_bookmarks(html: &str) -> Vec<BookmarkToken> {
    let mut tokens = Vec::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let start = i + 1;
        let mut j = start;
        let mut quote = 0u8;
        while j < bytes.len() {
            let b = bytes[j];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            j += 1;
        }
        if j >= bytes.len() {
            break;
        }
        let tag = &html[start..j];
        let trimmed = tag.trim_start();
        let search_from = usize::from(trimmed.starts_with('/'));
        let name_end = trimmed[search_from..]
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .map_or(trimmed.len(), |i| search_from + i);
        let name = trimmed[..name_end].to_ascii_lowercase();
        let after_tag = j + 1;
        match name.as_str() {
            "dl" => tokens.push(BookmarkToken::ListOpen),
            "/dl" => tokens.push(BookmarkToken::ListClose),
            "h3" => {
                if let Some(rel_end) = html[after_tag..].to_ascii_lowercase().find("</h3") {
                    let text = decode_entities(html[after_tag..after_tag + rel_end].trim());
                    tokens.push(BookmarkToken::FolderHeading(text));
                    i = after_tag + rel_end;
                    continue;
                }
            }
            "a" => {
                if let Some(href) = attr_value(trimmed, "href") {
                    let tags = attr_value(trimmed, "tags").unwrap_or_default();
                    let rel_end = html[after_tag..]
                        .to_ascii_lowercase()
                        .find("</a")
                        .unwrap_or(0);
                    let title = decode_entities(html[after_tag..after_tag + rel_end].trim());
                    tokens.push(BookmarkToken::Link { href, tags, title });
                    i = after_tag + rel_end;
                    continue;
                }
            }
            _ => {}
        }
        i = after_tag;
    }
    tokens
}
