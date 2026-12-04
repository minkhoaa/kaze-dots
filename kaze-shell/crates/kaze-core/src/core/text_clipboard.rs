pub type ClipboardCallback = Box<dyn FnOnce(Option<String>)>;

pub trait TextClipboard {
    fn clipboard_text(&mut self) -> Option<String>;
    fn set_clipboard_text(&mut self, text: String);

    fn request_clipboard_text(&mut self, callback: ClipboardCallback) {
        callback(self.clipboard_text());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Clipboard(Option<String>);
    impl TextClipboard for Clipboard {
        fn clipboard_text(&mut self) -> Option<String> {
            self.0.clone()
        }

        fn set_clipboard_text(&mut self, text: String) {
            self.0 = Some(text);
        }
    }

    #[test]
    fn default_request_delivers_cached_text_inline() {
        let mut clipboard = Clipboard(None);
        clipboard.request_clipboard_text(Box::new(|text| assert_eq!(text, None)));
        clipboard.set_clipboard_text("value".into());
        clipboard
            .request_clipboard_text(Box::new(|text| assert_eq!(text.as_deref(), Some("value"))));
    }
}
