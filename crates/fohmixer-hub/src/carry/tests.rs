use super::*;

const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$aGFzaGhhc2hoYXNo";

/// A data folder with these PIN hashes of before, and where they go.
fn before(text: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join(SECRETS_DIR)).unwrap();
    std::fs::write(dir.path().join(SECRETS_DIR).join(OLD_PINS), text).unwrap();
    let to = dir.path().join("login");
    (dir, to)
}

#[test]
fn a_new_pc_has_nothing_to_take_over() {
    let dir = tempfile::tempdir().unwrap();
    let to = dir.path().join("login");
    pins(dir.path(), &to).unwrap();
    assert!(!to.exists());
    for nothing in ["{}", r#"{"engineer": null}"#] {
        let (dir, to) = before(nothing);
        pins(dir.path(), &to).unwrap();
        assert!(!to.exists(), "{nothing}");
    }
}

#[test]
fn both_pins_are_taken_over_once_and_the_old_file_stays() {
    let old = format!(r#"{{"engineer": "{HASH}", "mbc": "{HASH}x"}}"#);
    let (dir, to) = before(&old);
    pins(dir.path(), &to).unwrap();
    let new = to.join(PINS_FILE);
    let taken: serde_json::Value = serde_json::from_slice(&std::fs::read(&new).unwrap()).unwrap();
    let want: serde_json::Value = serde_json::from_str(&old).unwrap();
    assert_eq!(taken, want);
    let kept = std::fs::read_to_string(dir.path().join(SECRETS_DIR).join(OLD_PINS)).unwrap();
    assert_eq!(kept, old);
    // A PIN set since then is not undone at the next start.
    std::fs::write(&new, "{}").unwrap();
    pins(dir.path(), &to).unwrap();
    assert_eq!(std::fs::read_to_string(&new).unwrap(), "{}");
}

#[test]
fn an_old_file_of_the_engineer_alone_is_taken_over() {
    let (dir, to) = before(&format!(r#"{{"engineer": "{HASH}"}}"#));
    pins(dir.path(), &to).unwrap();
    let names = wstack_login::Pins::new(&to, None).names().unwrap();
    assert_eq!(names, ["engineer"]);
}

#[test]
fn an_old_file_that_is_no_hashes_is_an_error_that_tells_nothing_of_it() {
    for text in [r#"{"engineer": "2468"}"#, r#"{"mbc": 2468}"#, "2468", ""] {
        let (dir, to) = before(text);
        let error = pins(dir.path(), &to).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData, "{text}");
        assert!(error.to_string().contains(OLD_PINS), "{error}");
        assert!(!error.to_string().contains("2468"), "{error}");
        assert!(!to.exists(), "{text}");
    }
    // One that is there and cannot be read is not a missing one.
    let (dir, to) = before("");
    let old = dir.path().join(SECRETS_DIR).join(OLD_PINS);
    std::fs::remove_file(&old).unwrap();
    std::fs::create_dir(&old).unwrap();
    assert!(pins(dir.path(), &to).is_err());
}
