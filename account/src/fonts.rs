pub struct Served {
    pub content_type: &'static str,
    pub body: &'static [u8],
}

pub const FACES: [(&str, &[u8]); 4] = [
    (
        "Fraunces72pt-Light.woff2",
        include_bytes!("../../site/fonts/Fraunces72pt-Light.woff2"),
    ),
    (
        "Fraunces72pt-Regular.woff2",
        include_bytes!("../../site/fonts/Fraunces72pt-Regular.woff2"),
    ),
    (
        "Inter-Regular.woff2",
        include_bytes!("../../site/fonts/Inter-Regular.woff2"),
    ),
    (
        "Inter-SemiBold.woff2",
        include_bytes!("../../site/fonts/Inter-SemiBold.woff2"),
    ),
];

pub const LICENSES: [(&str, &str); 2] = [
    (
        "OFL-Fraunces.txt",
        include_str!("../../site/fonts/OFL-Fraunces.txt"),
    ),
    (
        "OFL-Inter.txt",
        include_str!("../../site/fonts/OFL-Inter.txt"),
    ),
];

pub const LICENSE_FOR_FACE: [(&str, &str); 4] = [
    ("Fraunces72pt-Light.woff2", "OFL-Fraunces.txt"),
    ("Fraunces72pt-Regular.woff2", "OFL-Fraunces.txt"),
    ("Inter-Regular.woff2", "OFL-Inter.txt"),
    ("Inter-SemiBold.woff2", "OFL-Inter.txt"),
];

pub const FONT_FACE_CSS: &str = r#"
  @font-face {
    font-family: "Fraunces";
    src: url("/fonts/Fraunces72pt-Light.woff2") format("woff2");
    font-weight: 300;
    font-display: swap;
  }
  @font-face {
    font-family: "Fraunces";
    src: url("/fonts/Fraunces72pt-Regular.woff2") format("woff2");
    font-weight: 400;
    font-display: swap;
  }
  @font-face {
    font-family: "Inter";
    src: url("/fonts/Inter-Regular.woff2") format("woff2");
    font-weight: 400;
    font-display: swap;
  }
  @font-face {
    font-family: "Inter";
    src: url("/fonts/Inter-SemiBold.woff2") format("woff2");
    font-weight: 600;
    font-display: swap;
  }"#;

pub fn font(path: &str) -> Option<Served> {
    let name = path.strip_prefix("/fonts/")?;
    if let Some((_, text)) = LICENSES.iter().find(|(file, _)| *file == name) {
        return Some(Served {
            content_type: "text/plain; charset=utf-8",
            body: text.as_bytes(),
        });
    }
    FACES
        .iter()
        .find(|(file, _)| *file == name)
        .map(|(_, bytes)| Served {
            content_type: "font/woff2",
            body: bytes,
        })
}
