//! What the input trims ask of a Live set through its script (#319), and
//! how the answers read: the devices named as trims, which of them are
//! Live's Utility with a gain, the one write with its read back.

use std::collections::BTreeMap;

use fohmixer_proto::trim::{TRIM_CLASS, TRIM_NAME, TRIM_PARAM, tenths_of, value_of};
use serde_json::{Value, json};

use crate::eq::walk::{answered, get, items, refused};
use crate::live::client::LiveHandle;
use crate::rules::lufs::verdict::Monitoring;

/// A trim found: its device's name and its parameter's path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub path: String,
}

/// The devices of a list named as trims: name and path, in their order; a
/// name there again gets its number.
pub(super) fn named(list: &Value) -> Vec<Found> {
    let mut named: Vec<Found> = Vec::new();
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
        named.push(Found {
            name,
            path: item.path.to_string(),
        });
    }
    named
}

/// The reads of the devices named as trims.
pub(super) fn trim_reads(named: &[Found]) -> Vec<Value> {
    named
        .iter()
        .flat_map(|d| [get(&d.path, "class_name"), get(&d.path, "parameters")])
        .collect()
}

/// The trims among `named` from their reads' answers: Live's Utilities,
/// each with its gain's path.
pub(super) fn trims_in(named: Vec<Found>, slots: &[Value]) -> Vec<Found> {
    named
        .into_iter()
        .zip(slots.chunks(2))
        .filter_map(|(device, slots)| {
            let class = slots.first().and_then(answered).and_then(Value::as_str);
            let parameters = items(slots.get(1).and_then(answered)?);
            let gain = parameters.iter().find(|p| p.name == TRIM_PARAM)?;
            (class == Some(TRIM_CLASS)).then(|| Found {
                name: device.name,
                path: gain.path.to_string(),
            })
        })
        .collect()
}

/// Reads which of the devices named as trims are some.
pub(super) async fn trim_walk(live: LiveHandle, named: Vec<Found>) -> Result<Vec<Found>, String> {
    if named.is_empty() {
        return Ok(named);
    }
    let slots = live
        .call(trim_reads(&named))
        .await
        .map_err(|e| e.to_string())?;
    Ok(trims_in(named, &slots))
}

/// A write's commands: the value set, then read.
pub(super) fn write_commands(path: &str, tenths: i16) -> Vec<Value> {
    vec![
        json!({"target": path, "name": "set_prop",
            "args": {"prop": "value", "value": value_of(tenths)}}),
        get(path, "value"),
    ]
}

/// What the trim reads after a write of `tenths`; why it is not that.
pub(super) fn write_answer(tenths: i16, slots: &[Value]) -> Result<i16, String> {
    if let Some(why) = refused(slots.first()) {
        return Err(why);
    }
    let read = slots
        .get(1)
        .and_then(answered)
        .and_then(Value::as_f64)
        .map(tenths_of)
        .ok_or("the trim did not read back")?;
    if read == tenths {
        Ok(read)
    } else {
        Err(format!("Live reads {} dB", db(read)))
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
