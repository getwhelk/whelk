use std::path::Path;

pub fn write_private_file(path: &Path, contents: &str) -> Result<(), String> {
    use std::io::Write;

    let _ = std::fs::remove_file(path);

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut handle = options
        .open(path)
        .map_err(|why| format!("{} could not be written: {why}", path.display()))?;
    handle
        .write_all(contents.as_bytes())
        .and_then(|()| handle.sync_all())
        .map_err(|why| format!("{} could not be written: {why}", path.display()))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).map_err(|why| {
            format!(
                "{} could not be made unreadable to others: {why}",
                path.display()
            )
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> std::path::PathBuf {
        let at =
            std::env::temp_dir().join(format!("whelk-secret-file-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&at);
        std::fs::create_dir_all(&at).expect("directory");
        at
    }

    #[cfg(unix)]
    #[test]
    fn a_secret_is_never_written_into_a_file_others_could_already_read() {
        use std::os::unix::fs::PermissionsExt;
        let at = directory("already-there");
        let path = at.join("secret.conf");
        let witness = at.join("witness.conf");

        std::fs::write(&path, "left behind by an earlier build\n").expect("a wider file first");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).expect("0644");
        std::fs::hard_link(&path, &witness).expect("a second name for the same file");

        write_private_file(&path, "PrivateKey = secret\n").expect("written");

        assert!(
            !std::fs::read_to_string(&witness)
                .expect("the witness still reads")
                .contains("secret"),
            "the secret was written through a file that was already there, which the mode \
             argument cannot narrow: it applies only when open creates the file"
        );
        assert_eq!(
            std::fs::metadata(&path).expect("stat").permissions().mode() & 0o077,
            0,
            "a key readable by anybody else is the key given away"
        );
        let _ = std::fs::remove_dir_all(&at);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_planted_at_the_path_is_replaced_rather_than_written_through() {
        let at = directory("symlink");
        let path = at.join("secret.conf");
        let elsewhere = at.join("elsewhere.txt");
        std::fs::write(&elsewhere, "somebody else's file\n").expect("target");
        std::os::unix::fs::symlink(&elsewhere, &path).expect("planted");

        write_private_file(&path, "PrivateKey = secret\n").expect("written");

        assert_eq!(
            std::fs::read_to_string(&elsewhere).expect("still reads"),
            "somebody else's file\n",
            "following a planted symlink writes the key into a file somebody else chose"
        );
        assert!(std::fs::read_to_string(&path)
            .expect("reads")
            .contains("secret"));
        let _ = std::fs::remove_dir_all(&at);
    }

    #[test]
    fn the_contents_are_what_was_asked_for() {
        let at = directory("contents");
        let path = at.join("secret.conf");
        write_private_file(&path, "[Interface]\nPrivateKey = k\n").expect("written");
        assert_eq!(
            std::fs::read_to_string(&path).expect("reads"),
            "[Interface]\nPrivateKey = k\n"
        );
        let _ = std::fs::remove_dir_all(&at);
    }
}
