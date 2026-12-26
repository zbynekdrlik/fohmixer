//! The files of the secrets in `<data>/secrets/`: owner-only, never in git or
//! the config, and never half a file. One that may change is written by
//! `wstack_https::sealed`; here are those that never go over another.

use std::io::{self, Write};
use std::path::Path;

/// Sub-directory of the data folder holding every runtime secret.
pub const SECRETS_DIR: &str = "secrets";

/// The extension of a sealed file (`wstack_https::sealed`): `.dpapi` on the
/// PC, where Windows seals it for the hub's user, so only that account opens
/// it: the commands that store one run as that user. `.test` where nothing
/// seals it (other platforms are test-only).
#[cfg(windows)]
pub const SEALED_EXT: &str = "dpapi";
#[cfg(not(windows))]
pub const SEALED_EXT: &str = "test";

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
fn write_new_private(path: &Path, data: &[u8]) -> io::Result<()> {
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

/// Create `path` whole with `data`, never over a file that is there. Its
/// folder is made when it is not there.
pub(crate) fn create_private(path: &Path, data: &[u8]) -> io::Result<()> {
    create(path, |tmp| write_new_private(tmp, data))
}

/// [`create_private`] with `data` sealed for the hub's user.
pub(crate) fn create_sealed(path: &Path, data: &[u8]) -> io::Result<()> {
    create(path, |tmp| wstack_https::sealed::write(tmp, data))
}

/// What `write` makes of a temporary file next to `path` gets a second name,
/// which only a missing file can get, so a crash never leaves half a secret.
/// A temporary file that a crashed write left is removed first.
fn create(path: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let tmp = path.with_extension("new");
    let _ = std::fs::remove_file(&tmp);
    write(&tmp)?;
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
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
        for create in [create_private, create_sealed] {
            let error = create(&path, b"other").unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(stored(&path).unwrap().unwrap(), b"whole");
        }
        let left = std::fs::read_dir(path.parent().unwrap()).unwrap().count();
        assert_eq!(left, 1, "nothing is left behind");
    }

    #[test]
    fn a_sealed_file_is_made_once_and_opens_for_its_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SECRETS_DIR).join("pepper");
        create_sealed(&path, b"secret-bytes").unwrap();
        let opened = wstack_https::sealed::read(&path).unwrap();
        assert_eq!(opened.as_deref(), Some(&b"secret-bytes"[..]));
        #[cfg(windows)]
        assert_ne!(stored(&path).unwrap().unwrap(), b"secret-bytes");
        #[cfg(unix)]
        assert_eq!(mode(&path), 0o600);
    }

    #[test]
    fn a_missing_file_is_told_from_one_that_cannot_be_read() {
        let dir = tempfile::tempdir().unwrap();
        assert!(stored(&dir.path().join("none")).unwrap().is_none());
        assert!(stored(dir.path()).is_err(), "a folder is no file");
    }
}
