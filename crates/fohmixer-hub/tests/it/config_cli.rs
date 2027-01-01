//! `fohmixer-hub config check <file>` (#17) and `layout check <layout>
//! <config>` (#21) end to end: the installer runs them on the config it is
//! about to write and the layout the hub will serve, before it stops the
//! running hub.

use std::process::{Command, Output};

fn check(file: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["config", "check"])
        .arg(file)
        .output()
        .expect("run fohmixer-hub")
}

#[test]
fn a_good_config_passes_and_a_bad_one_is_exit_2_with_why() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fohmixer-hub.toml.check");
    std::fs::write(
        &file,
        "http_port = 8480\n[tls]\nname = \"foh.example.org\"\nport = 443\n",
    )
    .unwrap();
    let out = check(&file);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.ends_with(": OK\n"), "{stderr}");
    std::fs::write(
        &file,
        "http_port = 8480\n[tls]\nname = \"foh.example.org\"\n[acme]\nemail = \"owner@example.org\"\n",
    )
    .unwrap();
    let out = check(&file);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("fohmixer-hub.toml.check"), "{stderr}");
    assert!(stderr.contains("unknown field `acme`"), "{stderr}");
    assert!(out.stdout.is_empty());
}

#[test]
fn a_missing_file_or_argument_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let out = check(&dir.path().join("none.toml"));
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("reading config "));
    let out = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["config", "check"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("config check <file>"));
}

#[test]
fn config_check_refuses_an_unspecified_link_listen() {
    // #184: the instance link binds the LAN address it is given, never all.
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("fohmixer-hub.toml.check");
    let config = |listen: &str| {
        format!(
            "[[instances]]\nname = \"mbc\"\nport = 39103\n\
             [link]\nlisten = \"{listen}\"\ninstance = \"mbc\"\n"
        )
    };
    std::fs::write(&file, config("10.0.0.5:39201")).unwrap();
    let out = check(&file);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(&file, config("0.0.0.0:39201")).unwrap();
    let out = check(&file);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("never every address"), "{stderr}");
}

fn link_secret(dir: &std::path::Path, stdin: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["link", "set-secret"])
        .env("FOHMIXER_DATA", dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn fohmixer-hub");
    // The child may exit before reading stdin: the exit code is checked.
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes());
    child.wait_with_output().expect("wait for fohmixer-hub")
}

#[test]
fn link_set_secret_exits_2_on_a_short_secret() {
    use base64::Engine as _;
    let engine = base64::engine::general_purpose::STANDARD;
    let dir = tempfile::tempdir().unwrap();
    // Low-entropy secrets built at run time (never a secret-shaped literal).
    let short = format!("{}\n", engine.encode([6u8; 31]));
    let out = link_secret(dir.path(), &short);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("32 bytes in base64"));
    assert!(!dir.path().join("secrets").exists(), "nothing stored");
    let good = format!("{}\n", engine.encode([6u8; 32]));
    let out = link_secret(dir.path(), &good);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("stored the link secret (sealed)"),
        "{stderr}"
    );
    assert!(!stderr.contains(good.trim()), "never printed");
    assert!(out.stdout.is_empty());
    let stored = fohmixer_hub::link::load(&dir.path().join("secrets")).unwrap();
    assert_eq!(
        stored,
        Some(fohmixer_hub::link::LinkSecret::from_bytes([6; 32]))
    );
}

fn layout_check(layout: &std::path::Path, config: &std::path::Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["layout", "check"])
        .arg(layout)
        .arg(config)
        .output()
        .expect("run fohmixer-hub")
}

#[test]
fn a_layout_the_hub_would_serve_passes_and_another_is_exit_2_with_why() {
    let dir = tempfile::tempdir().unwrap();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    // The default instances: band and master.
    let config = dir.path().join("fohmixer-hub.toml.check");
    std::fs::write(&config, "http_port = 8480\n").unwrap();
    let out = layout_check(&fixtures.join("layout-ok.json"), &config);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.ends_with(": OK\n"), "{stderr}");
    // It does not validate.
    let out = layout_check(&fixtures.join("layout-bad.json"), &config);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("layout-bad.json"), "{stderr}");
    assert!(
        stderr.contains("pages[0].rows[0].sections[0].color"),
        "{stderr}"
    );
    // A schema 1 layout (the one before the redesign) does not parse.
    let old = dir.path().join("old.json");
    std::fs::write(
        &old,
        r#"{"schema": 1, "canvas": {"w": 2360, "h": 1640}, "pages": []}"#,
    )
    .unwrap();
    let out = layout_check(&old, &config);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("does not parse"), "{stderr}");
    // It binds an instance the config does not have.
    let band_only = dir.path().join("band-only.toml");
    std::fs::write(
        &band_only,
        "http_port = 8480\n[[instances]]\nname = \"band\"\nport = 39101\n",
    )
    .unwrap();
    let out = layout_check(&fixtures.join("layout-ok.json"), &band_only);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(r#"unknown instance "master""#), "{stderr}");
    // A layout that still holds STAGE AUT's own toggle (#104, D18): the
    // installer's check refuses it before anything stops.
    let ok = std::fs::read_to_string(fixtures.join("layout-ok.json")).unwrap();
    let with_toggle = ok.replacen(
        "\"rail\": [",
        r#""rail": [{"kind": "hub_toggle", "key": "stage_aut", "label": "STAGE AUT"}, "#,
        1,
    );
    assert_ne!(with_toggle, ok);
    let toggle = dir.path().join("hub-toggle.json");
    std::fs::write(&toggle, with_toggle).unwrap();
    let out = layout_check(&toggle, &config);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains("does not parse"), "{stderr}");
    assert!(stderr.contains("unknown variant `hub_toggle`"), "{stderr}");
    // A config the hub refuses, or a missing file, is exit 2 too.
    let out = layout_check(
        &fixtures.join("layout-ok.json"),
        &dir.path().join("none.toml"),
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("reading config "));
    let out = layout_check(&dir.path().join("none.json"), &config);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("reading layout "));
    let out = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["layout", "check"])
        .arg(fixtures.join("layout-ok.json"))
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("layout check <layout> <config>"));
}

fn markers(args: &[&std::ffi::OsStr]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .arg("markers")
        .args(args)
        .output()
        .expect("run fohmixer-hub")
}

#[test]
fn markers_plan_prints_each_tracks_marker_and_frame_writes_a_new_file() {
    // #68 PR C: the migration of a frame's strips bound by name.
    let dir = tempfile::tempdir().unwrap();
    let layout = dir.path().join("layout.json");
    std::fs::write(
        &layout,
        serde_json::to_vec(&serde_json::json!({
            "schema": 2,
            "default_page": "main",
            "pages": [{"id": "main", "title": "M", "rows": [{"sections": [
                {"kind": "group", "id": "g", "title": "Vocals", "controls": [
                    {"kind": "strip", "strip_kind": "standard", "mute_guard": true,
                     "binding": {"instance": "band", "anchor": {"kind": "track", "name": "Vox 1 #"}}}]}]}]}]
        }))
        .unwrap(),
    )
    .unwrap();
    let out = markers(&[std::ffi::OsStr::new("plan"), layout.as_os_str()]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "band\ttrack\tVox 1 #\t\"Vox\" +G:VOCALS:1 +MG\n"
    );
    assert!(stderr.contains("1 tracks planned"), "{stderr}");
    let converted = dir.path().join("converted.json");
    let out = markers(&[
        std::ffi::OsStr::new("frame"),
        layout.as_os_str(),
        converted.as_os_str(),
    ]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("1 tracks come from markers"), "{stderr}");
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&converted).unwrap()).unwrap();
    assert_eq!(
        written["pages"][0]["rows"][0]["sections"][0]["tags"],
        "VOCALS"
    );
    // Never over a file, and a layout that cannot be read is exit 2.
    let out = markers(&[
        std::ffi::OsStr::new("frame"),
        layout.as_os_str(),
        converted.as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("creating "));
    let out = markers(&[
        std::ffi::OsStr::new("plan"),
        dir.path().join("none.json").as_os_str(),
    ]);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("reading layout "));
    assert!(out.stdout.is_empty());
}

#[test]
fn markers_plan_says_what_stops_the_migration() {
    let dir = tempfile::tempdir().unwrap();
    let layout = dir.path().join("layout.json");
    std::fs::write(
        &layout,
        serde_json::to_vec(&serde_json::json!({
            "schema": 2,
            "default_page": "main",
            "pages": [{"id": "main", "title": "M", "rows": [{"sections": [
                {"kind": "group", "id": "g", "title": "G", "controls": [
                    {"kind": "strip", "strip_kind": "standard", "wide": true,
                     "binding": {"instance": "band", "anchor": {"kind": "track", "name": "Bass #"}}}]}]}]}]
        }))
        .unwrap(),
    )
    .unwrap();
    let out = markers(&[std::ffi::OsStr::new("plan"), layout.as_os_str()]);
    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "band\ttrack\tBass #\t\"Bass\" +G:G:1\n"
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr
            .contains(r#"problem: "Bass #" (band): its width, label, path or kind would be lost"#),
        "{stderr}"
    );
}

fn automation_token(dir: &std::path::Path, stdin: &str) -> Output {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .args(["automation", "set-token"])
        .env("FOHMIXER_DATA", dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn fohmixer-hub");
    let _ = child
        .stdin
        .take()
        .expect("stdin")
        .write_all(stdin.as_bytes());
    child.wait_with_output().expect("wait for fohmixer-hub")
}

#[test]
fn automation_set_token_exits_2_on_a_short_token_and_stores_a_good_one_sealed() {
    let dir = tempfile::tempdir().unwrap();
    // Built at run time (never a secret-shaped literal).
    let short = format!("{}\n", "a".repeat(31));
    let out = automation_token(dir.path(), &short);
    assert_eq!(out.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&out.stderr).contains("32 to 256 characters"));
    assert!(!dir.path().join("secrets").exists(), "nothing stored");
    let good = "b".repeat(40);
    let out = automation_token(dir.path(), &format!("{good}\n"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains("stored the automation token (sealed)"),
        "{stderr}"
    );
    assert!(!stderr.contains(&good), "never printed");
    assert!(out.stdout.is_empty());
    let stored = fohmixer_hub::automation::load(
        &fohmixer_hub::automation::AUTOMATION,
        &dir.path().join("secrets"),
    )
    .unwrap();
    assert_eq!(stored, fohmixer_hub::automation::AutomationToken::of(&good));
}

/// `command` of a token or key: a bad one is refused, a good one stored
/// sealed as `kind`, a file of its own.
fn stores_its_token_apart(command: &[&str], kind: &fohmixer_hub::automation::Kind) {
    use std::io::Write;
    let run = |dir: &std::path::Path, stdin: &str| {
        let mut child = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
            .args(command)
            .env("FOHMIXER_DATA", dir)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn fohmixer-hub");
        let _ = child
            .stdin
            .take()
            .expect("stdin")
            .write_all(stdin.as_bytes());
        child.wait_with_output().expect("wait for fohmixer-hub")
    };
    let dir = tempfile::tempdir().unwrap();
    // Built at run time (never a secret-shaped literal).
    let out = run(dir.path(), &format!("{} c\n", "a".repeat(31)));
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains(&format!("{} is visible ASCII, no space", kind.what)),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!dir.path().join("secrets").exists(), "nothing stored");
    let good = "c".repeat(40);
    let out = run(dir.path(), &format!("{good}\n"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(
        stderr.contains(&format!("stored {} (sealed)", kind.what)),
        "{stderr}"
    );
    assert!(!stderr.contains(&good), "never printed");
    assert!(out.stdout.is_empty());
    let secrets = dir.path().join("secrets");
    let stored = fohmixer_hub::automation::load(kind, &secrets).unwrap();
    assert_eq!(stored, fohmixer_hub::automation::AutomationToken::of(&good));
    // Its own file: no automation token was set.
    let automation =
        fohmixer_hub::automation::load(&fohmixer_hub::automation::AUTOMATION, &secrets).unwrap();
    assert_eq!(automation, None);
}

#[test]
fn stream_proof_set_token_exits_2_on_a_bad_token_and_stores_a_good_one_sealed_apart() {
    stores_its_token_apart(
        &["stream-proof", "set-token"],
        &fohmixer_hub::automation::STREAM_PROOF,
    );
}

#[test]
fn happening_set_token_exits_2_on_a_bad_token_and_stores_a_good_one_sealed_apart() {
    stores_its_token_apart(
        &["happening", "set-token"],
        &fohmixer_hub::automation::HAPPENING,
    );
}

#[test]
fn mixer_set_key_exits_2_on_a_bad_key_and_stores_a_good_one_sealed_apart() {
    let key = fohmixer_hub::automation::mixer_key("mbc");
    stores_its_token_apart(&["mixer", "set-key", "mbc"], &key);
}

#[test]
fn mixer_set_key_wants_the_instance_it_is_for() {
    for args in [&["mixer", "set-key"][..], &["mixer", "set-key", "../hall"]] {
        let out = Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
            .args(args)
            .output()
            .expect("run fohmixer-hub");
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(said.contains("mixer set-key <instance>"), "{said}");
    }
}

fn smixer(dir: &std::path::Path, args: &[&str]) -> (Option<i32>, String) {
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_fohmixer-hub"))
        .env("FOHMIXER_DATA", dir)
        .arg("smixer")
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code(),
        String::from_utf8_lossy(&out.stdout).trim().to_string(),
    )
}

#[test]
fn smixer_on_and_off_say_which_mixer_holds() {
    // #314.
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("fohmixer-hub.toml"),
        "[[instances]]\nname = \"mbc\"\nport = 39103\n",
    )
    .unwrap();
    let live = (Some(0), "mbc is Live, port 39103".to_string());
    let on = (Some(0), "mbc is smixer, port 39121".to_string());
    assert_eq!(smixer(dir.path(), &[]), live);
    assert_eq!(smixer(dir.path(), &["on"]), on);
    assert_eq!(smixer(dir.path(), &[]), on);
    assert_eq!(smixer(dir.path(), &["off"]), live);
    assert_eq!(smixer(dir.path(), &["maybe"]), (Some(2), String::new()));
    // A hub without an MBC mixer of its own.
    std::fs::remove_file(dir.path().join("fohmixer-hub.toml")).unwrap();
    assert_eq!(smixer(dir.path(), &["on"]), (Some(1), String::new()));
}
