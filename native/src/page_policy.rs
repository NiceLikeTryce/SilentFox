// SilentFox only loads HTTPS resources on the document origin. Policies that
// require a nonce, hash, different host or an unsupported source stay closed.
#[derive(Clone, Copy)]
pub struct PagePolicy {
    pub images: bool,
    pub scripts: bool,
    pub styles: bool,
    pub inline_style: bool,
    pub attributes: bool,
    pub forms: bool,
}
impl Default for PagePolicy {
    fn default() -> Self {
        Self {
            images: true,
            scripts: true,
            styles: true,
            inline_style: true,
            attributes: true,
            forms: true,
        }
    }
}
impl PagePolicy {
    pub fn restrict(mut self, header: &str) -> Self {
        self.scripts = false;
        for policy in header.split(',') {
            let directive = |name: &str| {
                policy.split(';').find_map(|d| {
                    let mut tokens = d.split_ascii_whitespace();
                    tokens
                        .next()
                        .filter(|k| k.eq_ignore_ascii_case(name))
                        .map(|_| tokens.collect::<Vec<_>>())
                })
            };
            let style = |name: &str| {
                directive(name)
                    .or_else(|| directive("style-src"))
                    .or_else(|| directive("default-src"))
            };
            let on_origin = |tokens: &Vec<&str>| {
                tokens.contains(&"'self'") || tokens.contains(&"*") || tokens.contains(&"https:")
            };
            let inline = |tokens: &Vec<&str>| {
                tokens.contains(&"'unsafe-inline'")
                    && !tokens
                        .iter()
                        .any(|s| s.starts_with("'nonce-") || s.starts_with("'sha"))
            };
            self.styles &= style("style-src-elem").as_ref().is_none_or(on_origin);
            self.images &= directive("img-src")
                .or_else(|| directive("default-src"))
                .as_ref()
                .is_none_or(on_origin);
            self.inline_style &= style("style-src-elem").as_ref().is_none_or(inline);
            self.attributes &= style("style-src-attr").as_ref().is_none_or(inline);
            self.forms &= directive("form-action").as_ref().is_none_or(on_origin)
                && directive("sandbox").is_none_or(|s| s.contains(&"allow-forms"));
            if directive("sandbox").is_some_and(|s| !s.contains(&"allow-same-origin")) {
                self.styles = false;
                self.images = false;
                self.forms = false;
            }
        }
        self
    }
}
