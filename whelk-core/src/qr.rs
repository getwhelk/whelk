#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QrModules {
    pub width: u32,
    pub dark: Vec<bool>,
}

#[uniffi::export]
pub fn qr_modules(text: String) -> Option<QrModules> {
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width() as u32;
    let dark = code
        .to_colors()
        .into_iter()
        .map(|color| color == qrcode::Color::Dark)
        .collect();
    Some(QrModules { width, dark })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_qr_is_square_and_carries_dark_modules() {
        let code = qr_modules("whelk-partner-grant".to_string()).expect("a short string encodes");
        assert!(code.width >= 21, "the smallest QR is 21 modules wide");
        assert_eq!(
            code.dark.len() as u32,
            code.width * code.width,
            "the matrix is width by width"
        );
        assert!(code.dark.iter().any(|&on| on), "a QR has dark modules");
        assert!(code.dark.iter().any(|&on| !on), "and light ones");
    }

    #[test]
    fn empty_text_still_encodes() {
        assert!(qr_modules(String::new()).is_some());
    }
}
