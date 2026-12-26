//! `fohmixer-hub pin set-engineer` end to end (from iemmixer's
//! `tests/pin_cli.rs` @ 22372bc): the PIN is read from stdin and only an
//! argon2id hash is stored in the data folder's `login/`.

use std::io::Write;
use std::process::{Command, Output, Stdio};

fn run_pin(dir: &std::path::Path, stdin: &str) -> Output {
    run_pin_as(dir, "set-engineer", stdin)
}

fn run_pin_as(dir: &std::path::Path, command: &str, stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["pin", command])
        .env("FOHMIXER_DATA", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn fohmixer-hub");
    // The child may exit before reading stdin; a broken pipe here is then
    // expected and the exit code is what the test checks.
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes());
    child.wait_with_output().expect("wait for fohmixer-hub")
}

fn stored(dir: &std::path::Path) -> Option<String> {
    stored_as(dir, "engineer")
}

fn stored_as(dir: &std::path::Path, role: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("login").join("pins.json")).ok()?;
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    json[role].as_str().map(str::to_string)
}

#[test]
fn set_engineer_stores_only_a_hash() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_pin(dir.path(), "2468\n");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("stored the engineer PIN hash"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let hash = stored(dir.path()).expect("a hash");
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    let text = std::fs::read_to_string(dir.path().join("login").join("pins.json")).unwrap();
    assert!(!text.contains("\"2468\""));
}

#[test]
fn an_invalid_pin_is_rejected_with_exit_2() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_pin(dir.path(), "12a4\n");
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("the PIN must be exactly 4 digits"));
    assert!(stored(dir.path()).is_none());
}

#[test]
fn a_lost_pepper_next_to_a_hash_is_an_error_with_exit_1() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run_pin(dir.path(), "2468\n").status.success());
    let secrets = dir.path().join("secrets");
    for entry in std::fs::read_dir(&secrets).unwrap() {
        let path = entry.unwrap().path();
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with("pepper"))
        {
            std::fs::remove_file(path).unwrap();
        }
    }
    let out = run_pin(dir.path(), "1357\n");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("I/O error"), "{stderr}");
    // The way out it names.
    assert!(stderr.contains("move"), "{stderr}");
    let login = dir.path().join("login");
    std::fs::rename(login.join("pins.json"), login.join("aside")).unwrap();
    assert!(run_pin(dir.path(), "1357\n").status.success());
}

#[test]
fn the_way_out_of_a_lost_pepper_works_after_an_update_too() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run_pin(dir.path(), "2468\n").status.success());
    let (secrets, login) = (dir.path().join("secrets"), dir.path().join("login"));
    // The PINs are where a hub before #321 kept them; one start takes them over.
    std::fs::rename(login.join("pins.json"), secrets.join("pin_hashes.json")).unwrap();
    assert!(run_pin_as(dir.path(), "set-mbc", "1357\n").status.success());
    for entry in std::fs::read_dir(&secrets).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("pepper") {
            std::fs::remove_file(path).unwrap();
        }
    }
    std::fs::rename(login.join("pins.json"), login.join("aside")).unwrap();
    let out = run_pin(dir.path(), "8642\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stored_as(dir.path(), "mbc").is_none(),
        "none of before is back"
    );
}

#[test]
fn the_usage_names_a_command_for_every_role() {
    let dir = tempfile::tempdir().unwrap();
    let out = run_pin_as(dir.path(), "set-nobody", "");
    let usage = String::from_utf8_lossy(&out.stderr);
    for role in fohmixer_proto::roles::Role::ALL {
        let command = format!("pin set-{}", role.as_str());
        assert!(usage.contains(&command), "{command}: {usage}");
    }
}

#[test]
fn pin_set_mbc_stores_a_hash_and_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run_pin(dir.path(), "2468\n").status.success());
    let out = run_pin_as(dir.path(), "set-mbc", "1357\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "{stderr}");
    assert!(stderr.contains("stored the mbc PIN hash"), "{stderr}");
    let hash = stored_as(dir.path(), "mbc").expect("an MBC hash");
    assert!(hash.starts_with("$argon2id$"), "{hash}");
    assert_ne!(Some(hash), stored(dir.path()));
    let text = std::fs::read_to_string(dir.path().join("login").join("pins.json")).unwrap();
    assert!(!text.contains("\"1357\""));
}

#[test]
fn pin_set_review_stores_a_third_pin_and_refuses_a_mixers() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run_pin(dir.path(), "2468\n").status.success());
    assert!(run_pin_as(dir.path(), "set-mbc", "1357\n").status.success());
    for (pin, whose) in [("2468\n", "engineer"), ("1357\n", "mbc")] {
        let out = run_pin_as(dir.path(), "set-review", pin);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{stderr}");
        let why = format!("the review and {whose} PINs must differ");
        assert!(stderr.contains(&why), "{stderr}");
        assert!(stored_as(dir.path(), "review").is_none());
    }
    let out = run_pin_as(dir.path(), "set-review", "9753\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("stored the review PIN hash"), "{stderr}");
    assert!(stored_as(dir.path(), "review").is_some());
}

#[test]
fn pin_set_mbc_with_the_engineer_pin_exits_2() {
    let dir = tempfile::tempdir().unwrap();
    assert!(run_pin(dir.path(), "2468\n").status.success());
    let out = run_pin_as(dir.path(), "set-mbc", "2468\n");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(
        stderr.contains("the mbc and engineer PINs must differ"),
        "{stderr}"
    );
    assert!(stored_as(dir.path(), "mbc").is_none());
}
