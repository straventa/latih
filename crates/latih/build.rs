//! Lists the files of `assets/`, the built web page, so that the command holds
//! them. The folder may be missing or empty.

use std::fmt::Write;
use std::path::Path;
use std::{env, fs, io};

fn list(dir: &Path, root: &Path, out: &mut String) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<io::Result<_>>()?;
    entries.sort_by_key(|entry| entry.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            list(&path, root, out)?;
        } else if let Ok(name) = path.strip_prefix(root) {
            let name = name.to_string_lossy().replace('\\', "/");
            let _ = writeln!(out, "    ({name:?}, include_bytes!({:?})),", path);
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let root = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap_or_default()).join("assets");
    // A path that does not exist would make cargo build this crate every time.
    println!(
        "cargo:rerun-if-changed={}",
        if root.is_dir() { "assets" } else { "." }
    );
    let mut out = String::from("static ASSETS: &[(&str, &[u8])] = &[\n");
    if root.is_dir() {
        list(&root, &root, &mut out)?;
    }
    out.push_str("];\n");
    let target = env::var("OUT_DIR").unwrap_or_default();
    fs::write(Path::new(&target).join("assets.rs"), out)
}
