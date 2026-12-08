use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};

const SIGNATURE_CONTEXT: &[u8] = b"whelk-enterprise-module-v1\n";
const PRIVATE_FILE: &str = "module-key.private";

pub const KEY_USAGE: &str = "Usage: xtask module-key new --out <dir>";
pub const SIGN_USAGE: &str = "Usage: xtask module-sign --key <private> --kid <kid> <module-file>";

pub fn run_key(args: &[String]) -> ExitCode {
    let out = match args {
        [verb, flag, dir] if verb == "new" && flag == "--out" => PathBuf::from(dir),
        _ => return usage(KEY_USAGE),
    };
    let mut seed = [0u8; 32];
    if let Err(why) = getrandom::fill(&mut seed) {
        return refuse(&format!(
            "the system random source failed ({why}). No key was written. Run the command again."
        ));
    }
    match write_new_key(&out, &seed) {
        Ok((kid, public)) => {
            println!("{}", table_entry(&kid, &public));
            ExitCode::SUCCESS
        }
        Err(why) => refuse(&why),
    }
}

pub fn run_sign(args: &[String]) -> ExitCode {
    let (key, kid, module) = match args {
        [k, key, i, kid, module] if k == "--key" && i == "--kid" => {
            (Path::new(key), kid.as_str(), Path::new(module))
        }
        _ => return usage(SIGN_USAGE),
    };
    match sign_file(key, kid, module) {
        Ok(path) => {
            println!("Wrote {}.", path.display());
            ExitCode::SUCCESS
        }
        Err(why) => refuse(&why),
    }
}

pub fn write_new_key(out: &Path, seed: &[u8; 32]) -> Result<(String, String), String> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(out)
        .map_err(|why| {
            format!(
                "could not make {} ({why}). Name a directory this account can write.",
                out.display()
            )
        })?;
    let path = out.join(PRIVATE_FILE);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .map_err(|why| {
            format!(
                "could not create {} ({why}). The command never replaces a key. Move the old key away, or name another --out.",
                path.display()
            )
        })?;
    writeln!(file, "{}", hex(seed))
        .map_err(|why| format!("could not write {} ({why}).", path.display()))?;
    let public = hex(SigningKey::from_bytes(seed).verifying_key().as_bytes());
    Ok((kid_for(&public), public))
}

pub fn kid_for(public_hex: &str) -> String {
    let digest = Sha256::digest(public_hex.as_bytes());
    format!("module-{}", &hex(&digest)[..16])
}

pub fn table_entry(kid: &str, public_hex: &str) -> String {
    format!("(\"{kid}\", \"{public_hex}\"),")
}

pub fn sign_file(key: &Path, kid: &str, module: &Path) -> Result<PathBuf, String> {
    if kid.is_empty() {
        return Err("--kid is empty. Pass the kid that `xtask module-key new` printed.".into());
    }
    let seed = read_seed(key)?;
    let bytes = fs::read(module).map_err(|why| {
        format!(
            "could not read the module {} ({why}). Check the path.",
            module.display()
        )
    })?;
    let path = PathBuf::from(format!("{}.sig", module.display()));
    fs::write(&path, signature_json(&seed, kid, &bytes))
        .map_err(|why| format!("could not write {} ({why}).", path.display()))?;
    Ok(path)
}

pub fn signature_json(seed: &[u8; 32], kid: &str, module: &[u8]) -> String {
    let message = [SIGNATURE_CONTEXT, Sha256::digest(module).as_slice()].concat();
    let signature = SigningKey::from_bytes(seed).sign(&message);
    serde_json::json!({
        "kid": kid,
        "signature": base64_url(&signature.to_bytes()),
    })
    .to_string()
}

fn read_seed(key: &Path) -> Result<[u8; 32], String> {
    let text = fs::read_to_string(key).map_err(|why| {
        format!(
            "could not read the private key {} ({why}). Pass the module-key.private file that `xtask module-key new` wrote.",
            key.display()
        )
    })?;
    unhex(text.trim())
        .and_then(|bytes| <[u8; 32]>::try_from(bytes).ok())
        .ok_or_else(|| {
            format!(
                "{} is not a module private key. Pass the module-key.private file that `xtask module-key new` wrote.",
                key.display()
            )
        })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

fn base64_url(bytes: &[u8]) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes)
}

fn usage(text: &str) -> ExitCode {
    eprintln!("{text}");
    ExitCode::from(2)
}

fn refuse(why: &str) -> ExitCode {
    eprintln!("error: {why}");
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = "../whelk-server/tests/fixtures/module-signing";
    const TEST_SEED: [u8; 32] = [3; 32];
    const TEST_KID: &str = "test-module-key";

    #[test]
    fn module_sign_writes_the_signature_the_server_fixture_holds() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let key = dir.path().join(PRIVATE_FILE);
        fs::write(&key, format!("{}\n", hex(&TEST_SEED))).expect("the test key");
        let module = dir.path().join("module.bin");
        fs::copy(Path::new(FIXTURE).join("module.bin"), &module).expect("the fixture module");
        let written = sign_file(&key, TEST_KID, &module).expect("the module signs");
        let expected = fs::read_to_string(Path::new(FIXTURE).join("module.bin.sig"))
            .expect("the fixture signature");
        assert_eq!(
            fs::read_to_string(written).expect("the signature reads"),
            expected.trim_end()
        );
    }

    #[test]
    fn a_new_key_is_private_and_prints_its_public_half() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().expect("a temporary directory");
        let out = dir.path().join("keys");
        let (kid, public) = write_new_key(&out, &TEST_SEED).expect("the key writes");
        let private = out.join(PRIVATE_FILE);
        let mode = fs::metadata(&private)
            .expect("the key")
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(read_seed(&private).expect("the key reads"), TEST_SEED);
        assert_eq!(
            public,
            hex(SigningKey::from_bytes(&TEST_SEED)
                .verifying_key()
                .as_bytes())
        );
        assert!(kid.starts_with("module-") && kid.len() == 23, "{kid}");
        assert_eq!(
            table_entry(&kid, &public),
            format!("(\"{kid}\", \"{public}\"),")
        );
        let again = write_new_key(&out, &[4; 32]).expect_err("a second key is refused");
        assert!(again.contains("never replaces a key"), "{again}");
        assert_eq!(read_seed(&private).expect("the key reads"), TEST_SEED);
    }

    #[test]
    fn base64_url_has_no_padding() {
        assert_eq!(base64_url(b""), "");
        assert_eq!(base64_url(b"f"), "Zg");
        assert_eq!(base64_url(b"fo"), "Zm8");
        assert_eq!(base64_url(b"foo"), "Zm9v");
        assert_eq!(base64_url(&[0xfb, 0xff]), "-_8");
    }
}
