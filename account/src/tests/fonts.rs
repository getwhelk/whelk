use super::{get, Fake};
use crate::fonts::*;

fn declared() -> Vec<&'static str> {
    FONT_FACE_CSS
        .split("url(\"")
        .skip(1)
        .filter_map(|rest| rest.split('"').next())
        .collect()
}

#[test]
fn a_path_outside_fonts_is_not_a_font() {
    assert!(font("/").is_none());
    assert!(font("/checkout").is_none());
}

#[test]
fn a_name_the_map_does_not_hold_is_refused() {
    assert!(font("/fonts/../worker.js").is_none());
    assert!(font("/fonts/Fraunces72pt-Bold.woff2").is_none());
}

#[test]
fn every_face_is_served_as_the_bytes_of_the_one_copy_in_site_fonts() {
    for (name, bytes) in FACES {
        let served = font(&format!("/fonts/{name}")).expect("the face is served");
        assert_eq!(served.content_type, "font/woff2");
        assert_eq!(&served.body[..4], b"wOF2", "{name} is a woff2 file");
        let on_disk = std::fs::read(format!(
            "{}/../site/fonts/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .expect("the face exists");
        assert_eq!(bytes, on_disk.as_slice());
    }
}

#[test]
fn bytes_are_served_as_woff2_and_cacheable_but_not_immutable() {
    let reply = get("/fonts/Inter-Regular.woff2", &Fake::default());
    assert_eq!(reply.status, 200);
    assert_eq!(reply.header("content-type"), Some("font/woff2"));
    let cache = reply.header("cache-control").expect("a cache policy");
    assert!(cache.contains("max-age="));
    assert!(!cache.contains("immutable"));
}

#[test]
fn a_font_is_served_only_to_a_get() {
    let fake = Fake::default();
    let reply = super::fetch(
        super::Call {
            method: "HEAD",
            path: "/fonts/Inter-Regular.woff2",
            ..super::Call::default()
        },
        &crate::Config::default(),
        &fake,
    );
    assert_eq!(reply.status, 404);
}

#[test]
fn every_face_this_origin_serves_names_a_license_text() {
    let faces: Vec<&str> = declared()
        .iter()
        .filter_map(|path| path.strip_prefix("/fonts/"))
        .collect();
    assert!(!faces.is_empty());
    for face in faces {
        assert!(
            LICENSE_FOR_FACE.iter().any(|(name, _)| *name == face),
            "{face} has no license"
        );
    }
}

#[test]
fn each_license_text_is_served_as_text() {
    for (_, license) in LICENSE_FOR_FACE {
        let reply = get(&format!("/fonts/{license}"), &Fake::default());
        assert_eq!(reply.status, 200, "{license} is not served");
        assert!(reply
            .header("content-type")
            .expect("a type")
            .contains("text/plain"));
        let text = reply.text();
        assert!(text.contains("Copyright"));
        assert!(text.contains("SIL OPEN FONT LICENSE"));
    }
}

#[test]
fn a_license_name_the_map_does_not_hold_is_refused() {
    assert!(font("/fonts/OFL-Newsreader.txt").is_none());
    assert!(font("/fonts/../NOTICES.md").is_none());
}

#[test]
fn every_declared_face_is_a_name_the_route_can_answer() {
    let declared = declared();
    assert!(!declared.is_empty());
    for path in declared {
        assert!(path.starts_with("/fonts/"));
        assert!(font(path).is_some(), "{path} is declared and not served");
    }
}

#[test]
fn every_page_that_declares_a_face_is_allowed_to_fetch_it() {
    for path in ["/", "/done"] {
        let reply = get(path, &Fake::default());
        if !reply.text().contains("@font-face") {
            continue;
        }
        let policy = reply.header("content-security-policy").expect("a policy");
        assert!(policy.contains("font-src 'self'"), "{path} declares a face");
        let font_src = policy
            .split(';')
            .find(|d| d.trim().starts_with("font-src"))
            .expect("font-src");
        assert!(
            !font_src.contains("http:") && !font_src.contains("https:"),
            "{path} font-src names a host"
        );
    }
}

#[test]
fn the_page_sets_its_heading_in_the_display_serif() {
    let html = get("/", &Fake::default()).text();
    assert!(html.contains("--display:"));
    assert!(html.contains("\"Fraunces\""));
    assert!(html.contains("font-family: var(--display)"));
    assert!(!html.contains("fonts.googleapis.com"));
    assert!(!html.contains("fonts.gstatic.com"));
    assert!(html.contains("url(\"/fonts/"));
}
