use std::path::{Path, PathBuf};

const FACES: [(&str, &[u8]); 6] = [
    (
        "Fraunces72pt-Light.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Fraunces72pt-Light.ttf"),
    ),
    (
        "Fraunces72pt-Regular.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Fraunces72pt-Regular.ttf"),
    ),
    (
        "Inter-Regular.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Inter-Regular.ttf"),
    ),
    (
        "Inter-Medium.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Inter-Medium.ttf"),
    ),
    (
        "Inter-SemiBold.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Inter-SemiBold.ttf"),
    ),
    (
        "Inter-Bold.ttf",
        include_bytes!("../../Whelk/Resources/Fonts/Inter-Bold.ttf"),
    ),
];

const LICENSES: [(&str, &[u8]); 2] = [
    (
        "OFL-Fraunces.txt",
        include_bytes!("../../Whelk/Resources/Fonts/OFL-Fraunces.txt"),
    ),
    (
        "OFL-Inter.txt",
        include_bytes!("../../Whelk/Resources/Fonts/OFL-Inter.txt"),
    ),
];

const SYSTEM_CONFIGS: [&str; 3] = [
    "/etc/fonts/fonts.conf",
    "/usr/share/fontconfig/fonts.conf",
    "/usr/local/etc/fonts/fonts.conf",
];

pub fn install(data_directory: &Path) -> Option<PathBuf> {
    install_with(std::env::var_os("FONTCONFIG_FILE"), data_directory)
}

fn install_with(existing: Option<std::ffi::OsString>, data_directory: &Path) -> Option<PathBuf> {
    let fonts = data_directory.join("fonts");
    let configuration = data_directory.join("fontconfig").join("fonts.conf");

    let system: PathBuf = match existing {
        Some(value) => {
            let path = PathBuf::from(value);
            if path == configuration {
                previous_include(&configuration)?
            } else {
                path
            }
        }
        None => SYSTEM_CONFIGS
            .iter()
            .map(Path::new)
            .find(|p| p.exists())?
            .to_path_buf(),
    };

    for (name, bytes) in FACES.iter().chain(LICENSES.iter()) {
        write_if_changed(&fonts.join(name), bytes)?;
    }
    write_if_changed(&configuration, config_xml(&system, &fonts).as_bytes())?;

    unsafe { std::env::set_var("FONTCONFIG_FILE", &configuration) };
    Some(fonts)
}

fn previous_include(configuration: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(configuration).ok()?;
    let start =
        text.find("<include ignore_missing=\"yes\">")? + "<include ignore_missing=\"yes\">".len();
    let end = text[start..].find("</include>")? + start;
    let path = PathBuf::from(unescape(&text[start..end]));
    (path != configuration).then_some(path)
}

fn unescape(value: &str) -> String {
    value
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn config_xml(system: &Path, fonts: &Path) -> String {
    format!(
        "<?xml version=\"1.0\"?>\n\
         <!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n\
         <!-- Written by Whelk (RD-636). The include is what keeps every other\n\
              font on this machine; without it the interface would have one\n\
              family and no monospace. -->\n\
         <fontconfig>\n\
         \x20 <include ignore_missing=\"yes\">{}</include>\n\
         \x20 <dir>{}</dir>\n\
         </fontconfig>\n",
        escape(&system.to_string_lossy()),
        escape(&fonts.to_string_lossy()),
    )
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn write_if_changed(path: &Path, bytes: &[u8]) -> Option<()> {
    if std::fs::read(path).is_ok_and(|existing| existing == bytes) {
        return Some(());
    }
    std::fs::create_dir_all(path.parent()?).ok()?;
    std::fs::write(path, bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_configuration_keeps_the_system_one() {
        let xml = config_xml(Path::new("/etc/fonts/fonts.conf"), Path::new("/data/fonts"));
        assert!(xml.contains("<include ignore_missing=\"yes\">/etc/fonts/fonts.conf</include>"));
        assert!(xml.contains("<dir>/data/fonts</dir>"));
    }

    #[test]
    fn a_path_with_markup_in_it_is_escaped() {
        let xml = config_xml(
            Path::new("/etc/fonts/fonts.conf"),
            Path::new("/home/a&b/<c>/fonts"),
        );
        assert!(xml.contains("/home/a&amp;b/&lt;c&gt;/fonts"), "{xml}");
        assert!(!xml.contains("a&b"), "{xml}");
    }

    #[test]
    fn a_configuration_somebody_else_set_is_included() {
        let directory = std::env::temp_dir().join("whelk-fonts-existing");
        let _ = std::fs::remove_dir_all(&directory);
        let fonts = install_with(Some("/nix/store/x/fonts.conf".into()), &directory)
            .expect("the faces install beside somebody else's configuration");
        assert_eq!(fonts, directory.join("fonts"));
        let written = std::fs::read_to_string(directory.join("fontconfig").join("fonts.conf"))
            .expect("a configuration was written");
        assert!(written.contains("/nix/store/x/fonts.conf"), "{written}");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn our_own_configuration_is_not_included_by_itself() {
        let directory = std::env::temp_dir().join("whelk-fonts-self");
        let _ = std::fs::remove_dir_all(&directory);
        let ours = directory.join("fontconfig").join("fonts.conf");

        install_with(Some("/etc/fonts/fonts.conf".into()), &directory).expect("first launch");
        install_with(Some(ours.clone().into_os_string()), &directory).expect("second launch");

        let written = std::fs::read_to_string(&ours).expect("still a configuration");
        assert!(
            written.contains("/etc/fonts/fonts.conf"),
            "the real system file was kept: {written}"
        );
        assert!(
            !written.contains(&*ours.to_string_lossy()),
            "it includes itself: {written}"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_written_include_reads_back_unescaped() {
        let directory = std::env::temp_dir().join("whelk-fonts-roundtrip");
        let _ = std::fs::remove_dir_all(&directory);
        let ours = directory.join("fontconfig").join("fonts.conf");
        install_with(Some("/home/a&b/fonts.conf".into()), &directory).expect("first launch");
        assert_eq!(
            previous_include(&ours),
            Some(PathBuf::from("/home/a&b/fonts.conf"))
        );
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn the_faces_are_carried_in_the_binary() {
        for (name, face) in FACES {
            assert!(face.len() > 10_000, "{name} is {} bytes", face.len());
            assert_eq!(
                &face[..4],
                &[0x00, 0x01, 0x00, 0x00],
                "{name} is not TrueType"
            );
        }
        for (name, license) in LICENSES {
            assert!(
                String::from_utf8_lossy(license).contains("SIL Open Font License"),
                "{name} is the license that travels with the faces"
            );
        }
    }

    #[test]
    fn an_unchanged_file_is_not_rewritten() {
        let directory = std::env::temp_dir().join("whelk-fonts-unchanged");
        let path = directory.join("face.ttf");
        let _ = std::fs::remove_dir_all(&directory);
        assert!(write_if_changed(&path, b"abc").is_some());
        let first = std::fs::metadata(&path).unwrap().modified().unwrap();
        assert!(write_if_changed(&path, b"abc").is_some());
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), first);
        assert!(write_if_changed(&path, b"abcd").is_some());
        assert_eq!(std::fs::read(&path).unwrap(), b"abcd");
        let _ = std::fs::remove_dir_all(&directory);
    }
}
