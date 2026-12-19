#[derive(Clone, Default)]
pub struct Page {
    pub loading: bool,
    pub message: String,
}

impl Page {
    pub fn message(text: &str) -> Self {
        Self {
            loading: false,
            message: text.to_owned(),
        }
    }

    pub fn loading() -> Self {
        Self {
            loading: true,
            message: "Loading".to_owned(),
        }
    }
}
