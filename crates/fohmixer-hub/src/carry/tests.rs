use super::*;
use crate::test_certs::{DAY, TestCa};
use crate::ws::tests::logged;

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
    // Nor is a start over: with the file of now put aside, the PINs of
    // before, which may have been changed since, stay away.
    std::fs::rename(&new, to.join("aside")).unwrap();
    pins(dir.path(), &to).unwrap();
    assert!(!new.exists());
    // A PIN of now, and nothing taken over yet: it counts.
    std::fs::remove_file(to.join(TAKEN)).unwrap();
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

const NAME: &str = "foh.example.org";
const ABLESET: &str = "ableset.example.org";
const SITE: &str = "Mixer.example.org";

/// A hub's configuration with a name of each kind.
fn names(dir: &Path) -> Config {
    let text = format!(
        "[tls]\nname = \"{NAME}\"\n[ableset]\nname = \"{ABLESET}\"\n\
         [sites]\n\"{SITE}\" = \"http://127.0.0.1:8490\"\n"
    );
    Config::parse(&text, dir).unwrap()
}

/// Where the hub before kept the certificate and the key of each name.
fn old_folders(dir: &Path) -> [(&'static str, std::path::PathBuf); 3] {
    let tls = dir.join(TLS_DIR);
    let site = tls.join("sites").join("site-mixer.example.org");
    [
        (NAME, tls.clone()),
        (ABLESET, tls.join("ableset")),
        (SITE, site),
    ]
}

/// What is kept now of each name.
fn kept(config: &Config) -> Vec<Option<String>> {
    let shown = |(name, store): &(String, Store)| {
        let certificate = store.certificate(name).unwrap();
        certificate.map(|its| format!("{its:?}"))
    };
    stores(config).iter().map(shown).collect()
}

/// A certificate that ends at `until`, as [`kept`] shows it.
fn ends(until: u64) -> Option<String> {
    Some(format!("Certificate {{ until: {until}, .. }}"))
}

#[test]
fn a_new_pc_has_no_certificate_and_no_token_to_take_over() {
    let dir = tempfile::tempdir().unwrap();
    let config = names(dir.path());
    let log = logged(|| https(&config));
    assert_eq!(log, "", "nothing to say");
    assert_eq!(kept(&config), [None, None, None]);
    assert!(!dir.path().join(TLS_DIR).exists());
    // A hub without public names has nothing either.
    https(&Config::defaults(dir.path()));
}

#[test]
fn every_certificate_and_the_token_are_taken_over_once_and_the_old_files_stay() {
    let dir = tempfile::tempdir().unwrap();
    let config = names(dir.path());
    let ca = TestCa::new();
    let now = crate::events::now_secs();
    let mut old = Vec::new();
    for (n, (name, folder)) in old_folders(dir.path()).into_iter().enumerate() {
        std::fs::create_dir_all(&folder).unwrap();
        let (cert, key) = ca.leaf(name, now + (n as u64 + 1) * DAY);
        old.push((folder.join("cert.pem"), cert));
        old.push((folder.join("key.pem"), key));
    }
    for (path, text) in &old {
        std::fs::write(path, text).unwrap();
    }
    let secrets = dir.path().join(SECRETS_DIR);
    let token = secrets.join(format!("cloudflare_token.{SEALED_EXT}"));
    sealed::write(&token, "z".repeat(40).as_bytes()).unwrap();
    https(&config);
    let taken = [1, 2, 3].map(|days| ends(now + days * DAY));
    assert_eq!(kept(&config), taken);
    let first = &stores(&config)[0].1;
    let secret = |store: &Store| store.token().unwrap().unwrap().secret().to_string();
    assert_eq!(secret(first), "z".repeat(40));
    // The hub before can be put back.
    assert!(token.is_file());
    for (path, text) in &old {
        assert_eq!(&std::fs::read_to_string(path).unwrap(), text);
    }
    // What came since then is not undone at the next start.
    let end = ca.keep(&config, NAME);
    first
        .keep_token(&Token::parse(&"y".repeat(40)).unwrap())
        .unwrap();
    assert_eq!(logged(|| https(&config)), "");
    assert_eq!(kept(&config)[0], ends(end));
    assert_eq!(secret(first), "y".repeat(40));
}

#[test]
fn an_old_file_that_cannot_be_used_costs_only_itself_and_the_log_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let config = names(dir.path());
    let ca = TestCa::new();
    let end = crate::events::now_secs() + DAY;
    let [(_, first), (_, ableset), (_, site)] = old_folders(dir.path());
    let write = |folder: &Path, name: &str| {
        std::fs::create_dir_all(folder).unwrap();
        let (cert, key) = ca.leaf(name, end);
        std::fs::write(folder.join("cert.pem"), cert).unwrap();
        std::fs::write(folder.join("key.pem"), key).unwrap();
    };
    // Of another name; whole; with a key that cannot be read.
    write(&first, "old.example.org");
    write(&ableset, ABLESET);
    write(&site, SITE);
    std::fs::remove_file(site.join("key.pem")).unwrap();
    std::fs::create_dir(site.join("key.pem")).unwrap();
    let secrets = dir.path().join(SECRETS_DIR);
    let token = secrets.join(format!("cloudflare_token.{SEALED_EXT}"));
    sealed::write(&token, b"no token at all").unwrap();
    let log = logged(|| https(&config));
    assert_eq!(kept(&config), [None, ends(end), None]);
    assert!(stores(&config)[0].1.token().unwrap().is_none());
    let warned: Vec<&str> = log.lines().filter(|l| l.contains(" WARN ")).collect();
    assert_eq!(warned.len(), 3, "{log}");
    for (line, says) in warned.iter().zip([
        "the Cloudflare token of the hub before is not taken over: ",
        "the certificate is not for foh.example.org",
        "key.pem: ",
    ]) {
        assert!(line.contains(says), "{line}");
    }
    assert!(!log.contains("no token at all"), "{log}");
    // Half of a pair is no certificate, and nothing to say.
    std::fs::remove_dir(site.join("key.pem")).unwrap();
    assert_eq!(certificate(&site, &stores(&config)[2].1, SITE), Ok(()));
    assert_eq!(kept(&config)[2], None);
    // A key that is no text is told without a byte of it.
    std::fs::write(site.join("key.pem"), b"secret\xff").unwrap();
    let error = certificate(&site, &stores(&config)[2].1, SITE).unwrap_err();
    assert!(error.ends_with("key.pem: it is no text"), "{error}");
}

#[test]
fn a_certificate_kept_now_that_cannot_be_read_is_left_as_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let config = names(dir.path());
    let [(_, first), ..] = old_folders(dir.path());
    std::fs::create_dir_all(&first).unwrap();
    let (cert, key) = TestCa::new().leaf(NAME, crate::events::now_secs() + DAY);
    std::fs::write(first.join("cert.pem"), cert).unwrap();
    std::fs::write(first.join("key.pem"), key).unwrap();
    let new = first.join("certificate.sealed");
    std::fs::write(&new, "of now").unwrap();
    let token = first.join("cloudflare-token.sealed");
    std::fs::write(&token, "of now").unwrap();
    https(&config);
    assert_eq!(std::fs::read_to_string(new).unwrap(), "of now");
    assert_eq!(std::fs::read_to_string(token).unwrap(), "of now");
}
