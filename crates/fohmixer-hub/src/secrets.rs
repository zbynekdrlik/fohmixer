//! The files of the secrets in `<data>/secrets/`: owner-only, never in git or
//! the config, and never half a file.

use std::io::{self, Write};
use std::path::Path;

/// Sub-directory of the data folder holding every runtime secret.
pub const SECRETS_DIR: &str = "secrets";

/// The bytes of `path` as they are stored, or `None` when it does not exist:
/// a file that cannot be read is an error, never taken as missing.
pub(crate) fn stored(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Create `path` exclusively (never overwrite) and write `data`; owner-only on Unix.
pub(crate) fn write_new_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(data)?;
    file.sync_all()
}

/// Replace `path` whole with `data`: a new owner-only (Unix) temporary file
/// next to it, then a rename, so a crash never leaves half a secret. For the
/// secrets that are meant to change (a rotated token, a renewed key). A
/// temporary file a crashed write left is removed first; one that cannot be
/// removed fails the exclusive create below.
pub(crate) fn replace_private(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    write_new_private(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

/// Create `path` whole with `data`, never over a file that is there: a new
/// owner-only (Unix) temporary file next to it, then a second name for it,
/// which only a missing file can get. Its folder is made when it is not
/// there.
pub(crate) fn create_private(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let tmp = path.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    write_new_private(&tmp, data)?;
    let created = std::fs::hard_link(&tmp, path);
    let _ = std::fs::remove_file(&tmp);
    created
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    fn mode(path: &Path) -> u32 {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_new_file_is_whole_private_and_never_over_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("login").join("pins.json");
        // Left behind by a write that was cut off.
        std::fs::create_dir(dir.path().join("login")).unwrap();
        std::fs::write(path.with_extension("new"), "half").unwrap();
        create_private(&path, b"whole").unwrap();
        assert_eq!(stored(&path).unwrap().unwrap(), b"whole");
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
        let error = create_private(&path, b"other").unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(stored(&path).unwrap().unwrap(), b"whole");
        let left = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "nothing is left behind");
    }

    #[test]
    fn a_missing_file_is_told_from_one_that_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        assert!(stored(&dir.path().join("none")).unwrap().is_none());
        assert!(stored(dir.path()).is_err(), "a folder is no file");
    }
}
