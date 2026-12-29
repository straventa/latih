//! The failed request of `paid`, kept for `latih explain`. It can hold an access
//! token, so it is kept as the other secrets are.

use crate::init;
use crate::project::{Project, CLIENT_SECRET, PROVIDER_PUBLIC};
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

const FILE: &str = "paid_request.txt";

/// Removes the request of an earlier run.
pub fn forget(project: &Project) {
    let _ = fs::remove_file(project.key_file(FILE));
}

/// Saves the request, where git does not see it.
pub fn keep(project: &Project, request: &[u8]) -> Result<(), String> {
    ignore_all(&project.key_file(".gitignore"))?;
    forget(project);
    init::create(&project.key_file(FILE), request)
}

/// Sees that this .gitignore leaves out everything beside it. A project from an
/// older Latih may have none. Git does not follow a symlink here.
fn ignore_all(path: &Path) -> Result<(), String> {
    let cannot = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    match path.symlink_metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => init::create(path, b"*\n"),
        Err(e) => Err(cannot(e)),
        Ok(found) if !found.is_file() => Err(format!("{} is not a plain file", path.display())),
        Ok(_) => {
            let lines = fs::read(path).map_err(cannot)?;
            let mut lines = lines.split(|b| *b == b'\n');
            if lines.any(|line| line.strip_suffix(b"\r").unwrap_or(line) == b"*") {
                return Ok(());
            }
            let file = fs::OpenOptions::new().append(true).open(path);
            file.and_then(|mut file| file.write_all(b"\n*\n"))
                .map_err(cannot)
        }
    }
}

/// A path as one word for a shell.
fn word(path: &Path) -> String {
    let text = path.display().to_string();
    let plain = |c: char| c.is_ascii_alphanumeric() || "_-./".contains(c);
    if text.chars().all(plain) {
        text
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The command that explains the saved request, from the folder `check` ran in.
pub fn command(project: &Project, hmac: bool) -> String {
    let (flag, key) = match hmac {
        true => ("--secret-file", CLIENT_SECRET),
        false => ("--public-key-file", PROVIDER_PUBLIC),
    };
    format!(
        "latih explain --request {} {flag} {}",
        word(&project.key_file(FILE)),
        word(&project.key_file(key))
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ignore_file_is_added_to_and_a_symlink_is_left_alone() {
        let dir = std::env::temp_dir().join(format!("latih-ignore-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let ignore = dir.join(".gitignore");
        ignore_all(&ignore).unwrap();
        assert_eq!(fs::read(&ignore).unwrap(), b"*\n");
        // Lines that are not UTF-8 are kept.
        fs::write(&ignore, b"# \xe9\nold").unwrap();
        ignore_all(&ignore).unwrap();
        ignore_all(&ignore).unwrap();
        assert_eq!(fs::read(&ignore).unwrap(), b"# \xe9\nold\n*\n");
        #[cfg(unix)]
        {
            let shared = dir.join("shared");
            fs::write(&shared, "old\n").unwrap();
            fs::remove_file(&ignore).unwrap();
            std::os::unix::fs::symlink(&shared, &ignore).unwrap();
            assert!(ignore_all(&ignore).is_err());
            assert_eq!(fs::read(&shared).unwrap(), b"old\n");
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_path_is_one_word_for_a_shell() {
        assert_eq!(word(Path::new("a/b-1_2.txt")), "a/b-1_2.txt");
        assert_eq!(word(Path::new("a b;rm")), "'a b;rm'");
        assert_eq!(word(Path::new("$(x)")), "'$(x)'");
        assert_eq!(word(Path::new("it's")), r"'it'\''s'");
    }
}
