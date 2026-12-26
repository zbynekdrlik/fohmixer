//! What the input trims ask of a Live set through its script (#319), and
//! how the answers read: the devices named as trims, which of them are
//! Live's Utility with a gain, the one write with its read back.

use std::collections::BTreeMap;

use fohmixer_proto::trim::{TRIM_CLASS, TRIM_NAME, TRIM_PARAM, UNANSWERED, tenths_of, value_of};
use serde_json::{Value, json};

use super::super::autotune::PARAMETER_CLASS;
use crate::eq::walk::{answered, items, refused};
use crate::live::client::{LiveError, LiveHandle};
use crate::rules::lufs::verdict::Monitoring;

/// A trim found: its device's name, and its gain parameter's reference
/// (what is written) and path (what is followed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub id: String,
    pub path: String,
}

/// The devices of a list named as trims: name and reference, in their
/// order; a name there again gets its number.
pub(super) fn named(list: &Value) -> Vec<(String, String)> {
    let mut named = Vec::new();
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    for item in items(list) {
        if !item.name.starts_with(TRIM_NAME) {
            continue;
        }
        let n = seen.entry(item.name).or_insert(0);
        *n += 1;
        let name = match *n {
            1 => item.name.to_string(),
            n => format!("{} ({n})", item.name),
        };
        named.push((name, item.id.to_string()));
    }
    named
}

/// The reads of the devices named as trims, by their references: a path
/// could name another device by now.
pub(super) fn trim_reads(named: &[(String, String)]) -> Vec<Value> {
    let read = |id: &str, prop: &str| json!({"target": {"$ref": id}, "name": "get_prop", "args": {"prop": prop}});
    named
        .iter()
        .flat_map(|(_, id)| [read(id, "class_name"), read(id, "parameters")])
        .collect()
}

/// The trims among `named` from their reads' answers: Live's Utilities with
/// a gain. A refused answer fails them all: a mic whose trim cannot be read
/// is no mic without one.
pub(super) fn trims_in(
    named: Vec<(String, String)>,
    slots: &[Value],
) -> Result<Vec<Found>, String> {
    let mut trims = Vec::new();
    let mut slots = slots.iter();
    let mut said = || {
        let slot = slots.next();
        let why = || refused(slot).unwrap_or_default();
        slot.and_then(answered).ok_or_else(why)
    };
    for (name, _) in named {
        let (class, parameters) = (said()?, items(said()?));
        let gain = parameters.iter().find(|p| p.name == TRIM_PARAM);
        if let Some(gain) = gain.filter(|_| class.as_str() == Some(TRIM_CLASS)) {
            trims.push(Found {
                name,
                id: gain.id.to_string(),
                path: gain.path.to_string(),
            });
        }
    }
    Ok(trims)
}

/// Reads which of the devices named as trims are some.
pub(super) async fn trim_walk(
    live: LiveHandle,
    named: Vec<(String, String)>,
) -> Result<Vec<Found>, String> {
    if named.is_empty() {
        return Ok(Vec::new());
    }
    let slots = live
        .call(trim_reads(&named))
        .await
        .map_err(|e| e.to_string())?;
    trims_in(named, &slots)
}

/// A write's commands: the value of the parameter `id` set, then read.
pub(super) fn write_commands(id: &str, tenths: i16) -> Vec<Value> {
    let target = json!({"$ref": id, "class": PARAMETER_CLASS});
    vec![
        json!({"target": target, "name": "set_prop",
            "args": {"prop": "value", "value": value_of(tenths)}}),
        json!({"target": target, "name": "get_prop", "args": {"prop": "value"}}),
    ]
}

/// Why a write is not known to be done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failed {
    /// The trim has not the value.
    Refused(String),
    /// Nobody said: a Live that hangs does the write once it goes on.
    Unanswered(String),
}

impl Failed {
    /// What the page is told.
    pub(super) fn told(&self) -> String {
        match self {
            Self::Refused(why) => why.clone(),
            Self::Unanswered(_) => UNANSWERED.to_string(),
        }
    }
}

/// What the trim reads after a write of `tenths`; why it is not that.
pub(super) fn write_answer(
    tenths: i16,
    answer: Result<Vec<Value>, LiveError>,
) -> Result<i16, Failed> {
    let slots = match answer {
        Ok(slots) => slots,
        Err(LiveError::Refused(why)) => return Err(Failed::Refused(why)),
        Err(why) => return Err(Failed::Unanswered(why.to_string())),
    };
    if let Some(why) = refused(slots.first()) {
        return Err(Failed::Refused(why));
    }
    let read = slots.get(1).and_then(answered).and_then(Value::as_f64);
    match read.map(tenths_of) {
        Some(read) if read == tenths => Ok(read),
        Some(read) => Err(Failed::Refused(format!("Live reads {} dB", db(read)))),
        None => Err(Failed::Unanswered("the trim did not read back".to_string())),
    }
}

/// Tenths as dB for the records and messages.
pub(super) fn db(tenths: i16) -> f64 {
    f64::from(tenths) / 10.0
}

/// Live's monitoring state as the script encodes it (an enum with its
/// number, or the number).
pub(super) fn monitoring_of(value: &Value) -> Option<Monitoring> {
    let number = value.get("value").unwrap_or(value).as_i64()?;
    Monitoring::of(number)
}
