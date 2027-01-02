use super::*;
use crate::login::PINS_FILE;

fn set(dir: &Path, pin: &str) -> Result<(), ProvisionError> {
    run(dir, format!("{pin}\n").as_bytes())
}

fn pins(dir: &Path) -> Pins {
    let pepper = pepper::load_or_create(dir).unwrap();
    Pins::new(&dir.join(LOGIN_DIR), Some(pepper))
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
fn the_newest_pin_is_the_engineers_and_only_its_hash_is_stored() {
    let dir = tempfile::tempdir().unwrap();
    set(dir.path(), "1357").unwrap();
    set(dir.path(), "2468").unwrap();
    let pins = pins(dir.path());
    assert!(pins.is_of("engineer", "2468").unwrap());
    assert!(!pins.is_of("engineer", "1357").unwrap());
    let stored = std::fs::read_to_string(dir.path().join(LOGIN_DIR).join(PINS_FILE)).unwrap();
    assert!(!stored.contains("\"2468\"") && !stored.contains("\"1357\""));
}

#[test]
fn a_file_that_cannot_be_written_is_no_bad_pin() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(LOGIN_DIR), "in the way").unwrap();
    let error = set(dir.path(), "2468").unwrap_err();
    assert!(matches!(error, ProvisionError::Io(_)), "{error}");
}
