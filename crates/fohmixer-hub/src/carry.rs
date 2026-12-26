//! What a hub before #321 kept, taken over where the shared crates look for
//! it. Only once and only where the new file is missing; the old files stay,
//! and the hub before can be put back with them. This module goes with the
//! release after the one that brought it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use wstack_https::{Certificate, Store, Token, sealed};

use crate::config::Config;
use crate::https::{TLS_DIR, stores};
use crate::login::PINS_FILE;
use crate::secrets::{SEALED_EXT, SECRETS_DIR, create_private, stored};

/// The PIN hashes of before, in the secrets' folder: `{"engineer": …, "mbc": …}`.
const OLD_PINS: &str = "pin_hashes.json";

/// Beside the PINs of now once those of before were taken over: whoever puts
/// the file of now aside starts over, and does not get the old PINs back.
const TAKEN: &str = "pins-taken-over";

/// Takes the PIN hashes of before into the login's folder `to`: the pepper
/// and the hashes' parameters are the same, so every PIN stays as it was.
///
/// The error of an old file that is there and cannot be used says nothing of
/// what is in it: it may be a PIN written by hand.
pub fn pins(data_dir: &Path, to: &Path) -> io::Result<()> {
    let (new, taken) = (to.join(PINS_FILE), to.join(TAKEN));
    if new.try_exists()? || taken.try_exists()? {
        return Ok(());
    }
    let old = data_dir.join(SECRETS_DIR).join(OLD_PINS);
    let Some(text) = stored(&old)? else {
        return Ok(());
    };
    let wrong = || {
        let old = old.display();
        let why = format!("{old} holds no PIN hashes: move it aside and set the PINs again");
        io::Error::new(io::ErrorKind::InvalidData, why)
    };
    let hashes: BTreeMap<String, Option<String>> =
        serde_json::from_slice(&text).map_err(|_| wrong())?;
    let hashes: BTreeMap<String, String> = hashes
        .into_iter()
        .filter_map(|(name, hash)| Some((name, hash?)))
        .collect();
    if !hashes.values().all(|hash| hash.starts_with("$argon2id$")) {
        return Err(wrong());
    }
    if hashes.is_empty() {
        return Ok(());
    }
    create_private(&new, &serde_json::to_vec_pretty(&hashes)?)?;
    create_private(&taken, b"")?;
    let names: Vec<&String> = hashes.keys().collect();
    tracing::info!(?names, "took over the PINs of the hub before");
    Ok(())
}

/// Takes the certificates of before, with their keys, and the Cloudflare
/// token to where they are kept now. What cannot be taken costs only itself:
/// the log says why, and a new certificate is asked for.
pub fn https(config: &Config) {
    let tls = config.data_dir.join(TLS_DIR);
    let ableset = config.ableset.iter().map(|_| tls.join("ableset"));
    let sites = config.sites.keys().map(|name| {
        let folder = format!("site-{}", name.to_ascii_lowercase());
        tls.join("sites").join(folder)
    });
    let folders = std::iter::once(tls.clone()).chain(ableset).chain(sites);
    for ((name, store), folder) in stores(config).into_iter().zip(folders) {
        if folder == tls
            && let Err(why) = token(&config.data_dir, &store)
        {
            tracing::warn!("the Cloudflare token of the hub before is not taken over: {why}");
        }
        if let Err(why) = certificate(&folder, &store, &name) {
            tracing::warn!(
                name,
                "the certificate of the hub before is not taken over: {why}"
            );
        }
    }
}

/// The Cloudflare token of before, unless one is kept already.
fn token(data_dir: &Path, store: &Store) -> Result<(), String> {
    if !matches!(store.token(), Ok(None)) {
        return Ok(());
    }
    let old = data_dir
        .join(SECRETS_DIR)
        .join(format!("cloudflare_token.{SEALED_EXT}"));
    let Some(text) = sealed::read(&old).map_err(|e| format!("{}: {e}", old.display()))? else {
        return Ok(());
    };
    let token = Token::read(&text[..]).map_err(|e| format!("{}: {e}", old.display()))?;
    store.keep_token(&token)?;
    tracing::info!("took over the Cloudflare token of the hub before");
    Ok(())
}

/// The certificate for `name` in the `folder` of before, unless one is kept
/// already.
fn certificate(folder: &Path, store: &Store, name: &str) -> Result<(), String> {
    if !matches!(store.certificate(name), Ok(None)) {
        return Ok(());
    }
    let read = |file: &str| {
        let path = folder.join(file);
        let bytes = stored(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = bytes.map(String::from_utf8).transpose();
        // The error itself would have the key in it.
        text.map_err(|_| format!("{}: it is no text", path.display()))
    };
    let (Some(chain), Some(key)) = (read("cert.pem")?, read("key.pem")?) else {
        return Ok(());
    };
    let old = Certificate::read(format!("{chain}\n{key}"), name)
        .map_err(|why| format!("{}: {why}", folder.display()))?;
    store.keep_certificate(&old)?;
    tracing::info!(name, "took over the certificate of the hub before");
    Ok(())
}

#[cfg(test)]
#[path = "carry/tests.rs"]
mod tests;
