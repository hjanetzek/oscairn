// SPDX-License-Identifier: AGPL-3.0-or-later
//! oscairn-sign's `key` and `archive`, as tools/oscairn-sign has them: a key made readable only by
//! its owner, in the key file the C++ loadKey reads, never made twice; a package signed whole again,
//! its signature replaced by the next key's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]
#![cfg(unix)]

use oscairn_package::signing::{key_id, unhex, Key};
use std::path::{Path, PathBuf};
use std::process::Command;

fn sign(args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_oscairn-sign")).args(args).output().unwrap();
    (out.status.code().unwrap_or(-1), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn path(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn key_makes_a_private_key_once_and_archive_signs_a_package_again() {
    use std::os::unix::fs::PermissionsExt;
    let dir = Scratch(std::env::temp_dir().join(format!("oscairn-sign-tool-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&dir.0);
    let key = dir.0.join("Keys/nested/author.key");

    let (code, out, _) = sign(&["key", path(&key)]);
    assert_eq!(code, 0);
    let text = std::fs::read_to_string(&key).unwrap();
    let seed = text.strip_prefix("oscairn-key-1\n").and_then(|s| s.strip_suffix('\n')).expect("the key file's two lines");
    let public = Key::from_seed(&unhex::<32>(seed).expect("a seed of 64 hex digits")).public_key();
    assert_eq!(out, format!("key {} {public}\n", key_id(&public)));
    assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
    let (code, _, err) = sign(&["key", path(&key)]);
    assert_eq!((code, err), (1, format!("oscairn-sign: cannot make the key {} (it may exist already)\n", key.display())));
    assert_eq!(std::fs::read_to_string(&key).unwrap(), text, "a key is never made over another");
    assert_eq!(sign(&["key"]).0, 2);

    let other = dir.0.join("other.key");
    assert_eq!(sign(&["key", path(&other)]).0, 0);
    let assets = dir.0.join("assets");
    std::fs::create_dir_all(&assets).unwrap();
    std::fs::write(assets.join("one.txt"), "hello").unwrap();
    let package = dir.0.join("Lib.olib");
    assert_eq!(sign(&["asset-package", "--license", "CC0-1.0", path(&package), "org.example.lib", "1.0", "Lib", path(&assets)]).0, 0);
    assert!(sign(&["verify", path(&package)]).1.starts_with("archive org.example.lib unsigned\n"));
    for k in [&key, &other] {
        let id = key_id(&Key::from_seed(&unhex::<32>(std::fs::read_to_string(k).unwrap().get(14..78).unwrap()).unwrap()).public_key());
        let (code, out, _) = sign(&["archive", path(k), path(&package)]);
        assert_eq!((code, out), (0, format!("signed {} by {id}\n", package.display())));
        assert!(sign(&["verify", path(&package)]).1.starts_with(&format!("archive org.example.lib {id}\n")), "signed by {id} alone");
    }
    // Not a package: refused, and left as it was.
    let junk = dir.0.join("junk.olib");
    std::fs::write(&junk, "not a zip").unwrap();
    let (code, _, err) = sign(&["archive", path(&key), path(&junk)]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(std::fs::read(&junk).unwrap(), b"not a zip");
    // A key others can read is refused.
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(sign(&["archive", path(&key), path(&package)]).2.contains("can be read by others"));
}
