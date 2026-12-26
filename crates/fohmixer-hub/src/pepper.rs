//! The PIN pepper (copied from iemmixer's `iem-server/src/pepper.rs` @
//! 22372bc): 32 random bytes created once per data directory, in its
//! `secrets/`, apart from the hashes made with it (`login.rs`).
//! Windows: DPAPI-protected for the current user (`pepper.dpapi`,
//! `wstack_https::sealed`). Other platforms are test-only: an owner-only plain
//! file (`pepper.test`).
//! A pepper file that exists but cannot be read is an error — never replaced,
//! because a new pepper would silently invalidate every PIN hash. For the same
//! reason a missing pepper is created only while no PIN hash exists (first
//! run); a missing pepper next to stored PIN hashes is an error too.

use std::io;
use std::path::Path;

use rand_core::{OsRng, RngCore};

use wstack_login::{PEPPER as PEPPER_LEN, Pins};

use crate::login::{LOGIN_DIR, PINS_FILE};
use crate::secrets::{SECRETS_DIR, create_sealed};

/// File name of the stored pepper.
#[cfg(windows)]
pub const PEPPER_FILE: &str = "pepper.dpapi";
/// File name of the stored pepper.
#[cfg(not(windows))]
pub const PEPPER_FILE: &str = "pepper.test";

/// Load the pepper of `data_dir`, creating it on first use (no PIN is set
/// yet).
pub fn load_or_create(data_dir: &Path) -> io::Result<[u8; PEPPER_LEN]> {
    let path = data_dir.join(SECRETS_DIR).join(PEPPER_FILE);
    match kept(&path)? {
        Some(pepper) => Ok(pepper),
        None => {
            // A hash made with a lost pepper can never verify again: a new
            // pepper would lock the engineer out without a sign. A corrupt or
            // unreadable PIN store is its own error here (never guessed empty).
            let login = data_dir.join(LOGIN_DIR);
            if !Pins::new(&login, None).names()?.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!(
                        "the PIN pepper {pepper} is missing but {store} holds a PIN hash made \
                         with it; no new pepper was created because it would invalidate the \
                         PIN. Restore the pepper file (on Windows it only decrypts for the \
                         account that created it), or start over: move {store} aside, then run \
                         `fohmixer-hub pin set-engineer`",
                        pepper = path.display(),
                        store = login.join(PINS_FILE).display(),
                    ),
                ));
            }
            let mut pepper = [0u8; PEPPER_LEN];
            OsRng.fill_bytes(&mut pepper);
            create_sealed(&path, &pepper)?;
            tracing::info!(path = %path.display(), "created a new PIN pepper");
            // The hub and a `pin` command may both be making it: the one
            // that counts is the one in the file.
            kept(&path)?.ok_or_else(|| io::ErrorKind::NotFound.into())
        }
    }
}

/// The pepper in the file, `None` when there is no such file.
fn kept(path: &Path) -> io::Result<Option<[u8; PEPPER_LEN]>> {
    let Some(raw) = wstack_https::sealed::read(path)? else {
        return Ok(None);
    };
    let pepper = raw.as_slice().try_into().map_err(|_| {
        let why = format!(
            "{} does not hold a {PEPPER_LEN}-byte pepper",
            path.display()
        );
        io::Error::new(io::ErrorKind::InvalidData, why)
    })?;
    Ok(Some(pepper))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_once_and_reloads_the_same_pepper() {
        let dir = tempfile::tempdir().unwrap();
        let first = load_or_create(dir.path()).unwrap();
        let second = load_or_create(dir.path()).unwrap();
        assert_eq!(first, second);
        assert_ne!(first, [0u8; PEPPER_LEN]);
    }

    #[test]
    fn different_directories_get_different_peppers() {
        let a = load_or_create(tempfile::tempdir().unwrap().path()).unwrap();
        let b = load_or_create(tempfile::tempdir().unwrap().path()).unwrap();
        assert_ne!(a, b);
    }

    fn file(data_dir: &Path) -> std::path::PathBuf {
        data_dir.join(SECRETS_DIR).join(PEPPER_FILE)
    }

    /// A syntactically valid argon2id PHC string (the store checks the prefix).
    const PHC: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaGhhc2hoYXNo";

    fn write_pins(dir: &Path, json: &str) {
        std::fs::create_dir_all(dir.join(LOGIN_DIR)).unwrap();
        std::fs::write(dir.join(LOGIN_DIR).join(PINS_FILE), json).unwrap();
    }

    fn assert_refused_without_a_new_pepper(dir: &Path, store: &str) {
        write_pins(dir, store);
        let err = load_or_create(dir).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{err}");
        let msg = err.to_string();
        assert!(msg.contains("pepper") && msg.contains("missing"), "{msg}");
        assert!(msg.contains("fohmixer-hub pin set-engineer"), "{msg}");
        assert!(!file(dir).exists(), "no new pepper");
        assert_eq!(
            std::fs::read_to_string(dir.join(LOGIN_DIR).join(PINS_FILE)).unwrap(),
            store,
            "the PIN store is left as it was"
        );
    }

    #[test]
    fn a_missing_pepper_next_to_an_engineer_hash_is_an_error_not_a_new_pepper() {
        let dir = tempfile::tempdir().unwrap();
        assert_refused_without_a_new_pepper(dir.path(), &format!(r#"{{"engineer":"{PHC}"}}"#));
    }

    #[test]
    fn first_run_without_a_pin_store_creates_the_pepper() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!dir.path().join(LOGIN_DIR).exists());
        load_or_create(dir.path()).unwrap();
        assert!(file(dir.path()).is_file());
    }

    #[test]
    fn a_pin_store_without_hashes_does_not_block_a_new_pepper() {
        // Nothing to invalidate: an empty store is the same as no store.
        let dir = tempfile::tempdir().unwrap();
        write_pins(dir.path(), "{}");
        load_or_create(dir.path()).unwrap();
        assert!(file(dir.path()).is_file());
    }

    #[test]
    fn a_missing_pepper_next_to_a_corrupt_pin_store_is_an_error_not_a_new_pepper() {
        // A zero-byte or corrupt store is never guessed empty.
        let dir = tempfile::tempdir().unwrap();
        write_pins(dir.path(), "");
        assert!(load_or_create(dir.path()).is_err());
        assert!(!file(dir.path()).exists());
    }

    #[test]
    fn wrong_length_file_is_an_error_not_a_new_pepper() {
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"short").unwrap();
        assert!(load_or_create(dir.path()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"short");
    }

    #[test]
    fn an_unreadable_pepper_is_an_error_not_a_new_pepper() {
        // The path exists but is not a readable file: the read error comes
        // back; only a missing file creates a pepper (a create attempt would
        // fail with AlreadyExists instead).
        let dir = tempfile::tempdir().unwrap();
        let path = file(dir.path());
        std::fs::create_dir(path.parent().unwrap()).unwrap();
        std::fs::create_dir(&path).unwrap();
        let err = load_or_create(dir.path()).unwrap_err();
        assert_ne!(err.kind(), io::ErrorKind::AlreadyExists, "{err}");
        assert!(path.is_dir());
    }

    #[cfg(not(windows))]
    #[test]
    fn test_platforms_store_the_raw_pepper() {
        let dir = tempfile::tempdir().unwrap();
        let pepper = load_or_create(dir.path()).unwrap();
        assert_eq!(std::fs::read(file(dir.path())).unwrap(), pepper.to_vec());
    }

    #[cfg(windows)]
    #[test]
    fn windows_stores_the_pepper_dpapi_protected() {
        let dir = tempfile::tempdir().unwrap();
        let pepper = load_or_create(dir.path()).unwrap();
        let stored = std::fs::read(file(dir.path())).unwrap();
        assert_ne!(stored, pepper.to_vec());
        assert!(stored.len() > PEPPER_LEN);
    }

    #[cfg(unix)]
    #[test]
    fn pepper_file_is_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        load_or_create(dir.path()).unwrap();
        let mode = std::fs::metadata(file(dir.path()))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
