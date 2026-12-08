use std::fs;
use std::path::Path;

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let notices = root.join("NOTICES.md");
    let licenses = root.join("legal").join("licenses");
    println!("cargo:rerun-if-changed={}", notices.display());
    println!("cargo:rerun-if-changed={}", licenses.display());

    let mut text = fs::read_to_string(&notices).expect("NOTICES.md is readable");
    let mut texts: Vec<_> = fs::read_dir(&licenses)
        .expect("legal/licenses is readable")
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "txt"))
        .collect();
    texts.sort();
    for path in texts {
        println!("cargo:rerun-if-changed={}", path.display());
        let name = path.file_stem().unwrap().to_string_lossy();
        let body = fs::read_to_string(&path).expect("a license text is readable");
        text.push_str(&format!("\n\n---\n\n## {name}\n\n{}", body.trim_end()));
    }
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("third_party_notices.txt");
    fs::write(out, text).expect("the notices are written");
}
