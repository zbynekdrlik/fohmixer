//! PIN provisioning for `fohmixer-hub pin set-<role>` (`Role::as_str`): the
//! PIN is read from stdin, never from argv (process listings, shell history),
//! and only its argon2id hash is stored (`login.rs`), peppered with the
//! installation's pepper. No two roles have the same PIN: the login tells
//! the role by the PIN alone.

use std::io::BufRead;
use std::path::Path;

use fohmixer_proto::roles::Role;
use wstack_login::{PinError, Pins};

use crate::login::LOGIN_DIR;
use crate::{carry, pepper};

/// Digits of a PIN: the login page's keypad sends the fourth by itself.
const PIN_LEN: usize = 4;

#[derive(Debug, thiserror::Error)]
pub enum ProvisionError {
    /// Bad input: exit code 2.
    #[error("{0}")]
    Invalid(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

/// Read one line from `input` and check it is a valid PIN.
pub fn read_pin(mut input: impl BufRead) -> Result<String, ProvisionError> {
    let mut line = String::new();
    input.read_line(&mut line)?;
    let pin = line.trim_end_matches(['\r', '\n']).to_string();
    if pin.len() == PIN_LEN && pin.bytes().all(|b| b.is_ascii_digit()) {
        Ok(pin)
    } else {
        Err(ProvisionError::Invalid(format!(
            "the PIN must be exactly {PIN_LEN} digits"
        )))
    }
}

/// Makes `pin` the PIN of `role`, which ends the logins made with the one
/// before; refused (nothing written) when it is another role's.
///
/// The PINs of a hub before are taken over first, or this one would be the
/// only one from now on.
pub fn store_pin(data_dir: &Path, pin: &str, role: Role) -> Result<(), ProvisionError> {
    let folder = data_dir.join(LOGIN_DIR);
    carry::pins(data_dir, &folder)?;
    let pins = Pins::new(&folder, Some(pepper::load_or_create(data_dir)?));
    for other in Role::ALL.into_iter().filter(|other| *other != role) {
        if pins.is_of(other.as_str(), pin)? {
            return Err(ProvisionError::Invalid(format!(
                "the {} and {} PINs must differ",
                role.as_str(),
                other.as_str()
            )));
        }
    }
    pins.set(role.as_str(), pin).map_err(|error| match error {
        PinError::File(error) => ProvisionError::Io(error),
        error => ProvisionError::Invalid(error.to_string()),
    })
}

/// The whole `pin set-<role>` command.
pub fn run(data_dir: &Path, input: impl BufRead, role: Role) -> Result<(), ProvisionError> {
    let pin = read_pin(input)?;
    store_pin(data_dir, &pin, role)
}

#[cfg(test)]
#[path = "provision/tests.rs"]
mod tests;
