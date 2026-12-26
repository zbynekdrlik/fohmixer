//! What a hub before #321 kept, taken over where the shared crates look for
//! it. Only where the new file is missing, so once; the old files stay, and
//! the hub before can be put back with them. This module goes with the
//! release after the one that brought it.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use crate::login::PINS_FILE;
use crate::secrets::{SECRETS_DIR, create_private, stored};

/// The PIN hashes of before, in the secrets' folder: `{"engineer": …, "mbc": …}`.
const OLD_PINS: &str = "pin_hashes.json";

/// Takes the PIN hashes of before into the login's folder `to`: the pepper
/// and the hashes' parameters are the same, so every PIN stays as it was.
///
/// The error of an old file that is there and cannot be used says nothing of
/// what is in it: it may be a PIN written by hand.
pub fn pins(data_dir: &Path, to: &Path) -> io::Result<()> {
    let new = to.join(PINS_FILE);
    if new.try_exists()? {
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
    let names: Vec<&String> = hashes.keys().collect();
    tracing::info!(?names, "took over the PINs of the hub before");
    Ok(())
}

#[cfg(test)]
#[path = "carry/tests.rs"]
mod tests;
