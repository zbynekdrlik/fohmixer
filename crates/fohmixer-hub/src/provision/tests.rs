use super::*;
use crate::login::PINS_FILE;

fn set(dir: &Path, pin: &str, role: Role) -> Result<(), ProvisionError> {
    run(dir, format!("{pin}\n").as_bytes(), role)
}

fn pins(dir: &Path) -> Pins {
    let pepper = pepper::load_or_create(dir).unwrap();
    Pins::new(&dir.join(LOGIN_DIR), Some(pepper))
}

fn stored(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(LOGIN_DIR).join(PINS_FILE)).unwrap()
}

#[test]
fn read_pin_accepts_four_digits_and_trims_the_newline() {
    assert_eq!(read_pin("2468\r\n".as_bytes()).unwrap(), "2468");
    for wrong in ["246\n", "24680\n", "246a\n", ""] {
        let error = read_pin(wrong.as_bytes()).unwrap_err();
        assert!(matches!(error, ProvisionError::Invalid(_)), "{wrong}");
        assert_eq!(error.to_string(), "the PIN must be exactly 4 digits");
    }
}

#[test]
fn each_role_has_a_pin_of_its_own_and_only_its_hash_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    set(dir.path(), "2468", Role::Engineer).unwrap();
    set(dir.path(), "1357", Role::Mbc).unwrap();
    let pins = pins(dir.path());
    assert!(pins.is_of("engineer", "2468").unwrap());
    assert!(pins.is_of("mbc", "1357").unwrap());
    assert!(!pins.is_of("mbc", "2468").unwrap());
    let stored = stored(dir.path());
    assert!(!stored.contains("\"2468\"") && !stored.contains("\"1357\""));
}

#[test]
fn a_pin_of_another_role_is_refused_and_nothing_written() {
    let dir = tempfile::tempdir().unwrap();
    set(dir.path(), "2468", Role::Engineer).unwrap();
    let before = stored(dir.path());
    let error = set(dir.path(), "2468", Role::Mbc).unwrap_err();
    assert!(matches!(error, ProvisionError::Invalid(_)), "{error}");
    assert_eq!(error.to_string(), "the mbc and engineer PINs must differ");
    assert_eq!(stored(dir.path()), before);
    // One's own again is none of another's.
    set(dir.path(), "2468", Role::Engineer).unwrap();
}

#[test]
fn a_pin_set_before_the_new_hubs_first_start_leaves_the_others() {
    let dir = tempfile::tempdir().unwrap();
    set(dir.path(), "2468", Role::Engineer).unwrap();
    set(dir.path(), "1357", Role::Mbc).unwrap();
    // As a hub before #321 left it.
    let old = dir.path().join("secrets").join("pin_hashes.json");
    std::fs::rename(dir.path().join(LOGIN_DIR).join(PINS_FILE), &old).unwrap();
    set(dir.path(), "8642", Role::Mbc).unwrap();
    let pins = pins(dir.path());
    assert!(pins.is_of("engineer", "2468").unwrap());
    assert!(pins.is_of("mbc", "8642").unwrap());
}

#[test]
fn a_file_that_cannot_be_written_is_no_bad_pin() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LOGIN_DIR), "in the way").unwrap();
    let error = set(dir.path(), "2468", Role::Engineer).unwrap_err();
    assert!(matches!(error, ProvisionError::Io(_)), "{error}");
}
