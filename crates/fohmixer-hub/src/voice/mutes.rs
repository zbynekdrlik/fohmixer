//! What makes the hall silent (#360): the mutes of `[voice]` `silence`, as
//! commands to Live and as what its answers say, and what of them the hub
//! keeps on the disk while it holds them. Pure but for [`Kept`].

use std::io;
use std::path::Path;

use fohmixer_proto::layout::{Binding, is_strip_path};
use fohmixer_proto::meter::live_value;
use fohmixer_proto::path::PathError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::config::SilenceCfg;
use crate::eq::walk::{answered, get, refused};

/// A peak from here on is heard in the hall (dBFS).
const HEARD_DB: f64 = -50.0;
/// After so long nobody knows any more what the hall was like: the mutes
/// stay as they are.
pub const LEFT_MS: i64 = 3_600_000;

/// One mute: a track's own, or the value of a device's parameter on it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mute {
    track: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    parameter: Option<String>,
}

/// A mute as Live has it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen {
    pub muted: bool,
    /// Something goes through its track to the hall.
    pub sounds: bool,
}

/// `[voice]` `silence` as LOM paths.
pub fn mutes_of(silence: &[SilenceCfg]) -> Result<Vec<Mute>, PathError> {
    let target = |of: &SilenceCfg, path: Option<String>| {
        Binding {
            instance: String::new(),
            anchor: of.anchor.clone(),
            path,
        }
        .target()
    };
    let mute = |of: &SilenceCfg| {
        let parameter = of.path.clone().map(|path| target(of, Some(path)));
        Ok(Mute {
            track: target(of, None)?,
            parameter: parameter.transpose()?,
        })
    };
    silence.iter().map(mute).collect()
}

impl Mute {
    fn target(&self) -> (&str, &'static str) {
        match &self.parameter {
            Some(parameter) => (parameter, "value"),
            None => (&self.track, "mute"),
        }
    }

    /// Whether it is that of a mixer's strip (#385), and not a Live's.
    fn is_strip(&self) -> bool {
        is_strip_path(&self.track)
    }

    fn read(&self) -> Value {
        let (target, prop) = self.target();
        get(target, prop)
    }

    fn write(&self, muted: bool) -> Value {
        let (target, prop) = self.target();
        let value = match self.parameter {
            Some(_) => json!(if muted { 1.0 } else { 0.0 }),
            None => json!(muted),
        };
        json!({"target": target, "name": "set_prop", "args": {"prop": prop, "value": value}})
    }
}

/// How the mutes are, and whether their tracks are heard ([`seen`]).
pub fn look(mutes: &[Mute]) -> Vec<Value> {
    let both = |mute: &Mute| [mute.read(), get(&mute.track, "output_meter_level")];
    mutes.iter().flat_map(both).collect()
}

/// Every one of `mutes` so, and read back.
pub fn set(mutes: &[Mute], muted: bool) -> Vec<Value> {
    let both = |mute: &Mute| [mute.write(muted), mute.read()];
    mutes.iter().flat_map(both).collect()
}

/// A switch's answer: a track's is true or false, a parameter's a number.
fn is_muted(slot: Option<&Value>) -> Result<bool, String> {
    if let Some(why) = refused(slot) {
        return Err(why);
    }
    let value = slot.and_then(answered);
    let number = |value: &Value| value.as_f64().map(|v| v >= 0.5);
    let muted = value.and_then(|value| value.as_bool().or_else(|| number(value)));
    muted.ok_or_else(|| "a mute that is none".to_string())
}

/// What a [`look`] at `count` mutes saw, each for itself. A meter that cannot
/// be read is one that is heard: nobody can say that it is silent.
pub fn seen(slots: &[Value], count: usize) -> Vec<Result<Seen, String>> {
    let one = |at: usize| {
        let muted = is_muted(slots.get(at * 2))?;
        let level = slots.get(at * 2 + 1).and_then(answered);
        let level = level.and_then(Value::as_f64);
        Ok(Seen {
            muted,
            sounds: !muted && level.is_none_or(|level| level >= live_value(HEARD_DB)),
        })
    };
    (0..count).map(one).collect()
}

/// Whether each of the `count` mutes of a [`set`] is `muted` now.
pub fn is_set(slots: &[Value], count: usize, muted: bool) -> Vec<Result<(), String>> {
    let one = |at: usize| {
        if let Some(why) = refused(slots.get(at * 2)) {
            return Err(why);
        }
        if is_muted(slots.get(at * 2 + 1))? != muted {
            return Err(format!("mute {at} did not take it"));
        }
        Ok(())
    };
    (0..count).map(one).collect()
}

/// Whether the hall is silent: not when one mute is open, whatever the
/// others say; none: one did not say.
pub fn is_silent(seen: &[Result<Seen, String>]) -> Option<bool> {
    let opened = |one: &Result<Seen, String>| one.as_ref().is_ok_and(|seen| !seen.muted);
    if seen.iter().any(opened) {
        return Some(false);
    }
    seen.iter().all(Result::is_ok).then_some(true)
}

/// The file in the data folder that keeps them ([`Kept`]): a Live and a mixer
/// that stand in one place in turn (#390) have one each, so that a recording
/// with the one never loses what the other one still has to get back.
pub fn file_of(mutes: &[Mute]) -> &'static str {
    if mutes.iter().any(Mute::is_strip) {
        "voice-mixer.json"
    } else {
        "voice.json"
    }
}

/// The mutes the hub holds, open before: on the disk from before the first
/// is written until the last is given back, so a hub that went while it
/// recorded gives them back at its next start. One that was seen open again
/// is out of it: whoever mutes it after that means it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    /// When the hub last said that it holds them (UTC ms).
    pub at_ms: i64,
    pub open: Vec<Mute>,
}

impl Kept {
    /// Those of `mutes` that were open.
    pub fn of(mutes: &[Mute], seen: &[Seen], at_ms: i64) -> Self {
        let open = mutes.iter().zip(seen).filter(|(_, seen)| !seen.muted);
        Self {
            at_ms,
            open: open.map(|(mute, _)| mute.clone()).collect(),
        }
    }

    /// Those still muted (one that somebody opened meanwhile is theirs), and
    /// those that did not say.
    pub fn still(&self, seen: &[Result<Seen, String>]) -> (Vec<Mute>, Vec<Mute>) {
        let those = |is: fn(&Result<Seen, String>) -> bool| {
            let those = self.open.iter().zip(seen).filter(move |(_, seen)| is(seen));
            those.map(|(mute, _)| mute.clone()).collect()
        };
        (
            those(|seen| seen.as_ref().is_ok_and(|seen| seen.muted)),
            those(Result::is_err),
        )
    }

    /// Whether they are mutes of what stands there now, whose mutes are
    /// `mutes`: a Live knows nothing of a mixer's strips (#385).
    pub fn is_here(&self, mutes: &[Mute]) -> bool {
        let strips = mutes.iter().any(Mute::is_strip);
        self.open.iter().all(|mute| mute.is_strip() == strips)
    }

    pub fn is_old(&self, now_ms: i64) -> bool {
        now_ms.saturating_sub(self.at_ms) > LEFT_MS
    }

    pub fn write(&self, path: &Path) -> io::Result<()> {
        crate::atomic_write(path, &serde_json::to_string(self)?)
    }

    /// What is kept at `path`; none: nothing. A file that does not read is
    /// told and gone: nobody can act on it.
    pub fn read(path: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        match serde_json::from_str(&text) {
            Ok(kept) => Some(kept),
            Err(error) => {
                tracing::error!(%error, "voice: the kept mutes do not read; the hall stays as it is");
                Self::forget(path);
                None
            }
        }
    }

    pub fn forget(path: &Path) {
        if let Err(error) = std::fs::remove_file(path) {
            tracing::warn!(%error, "voice: the kept mutes' file stays");
        }
    }
}

#[cfg(test)]
mod tests {
    use fohmixer_proto::layout::Anchor;

    use super::*;

    fn a_track(name: &str, path: Option<&str>) -> SilenceCfg {
        SilenceCfg {
            anchor: Anchor::Track { name: name.into() },
            path: path.map(str::to_string),
        }
    }

    /// The hall's return, and the parameter of the ceiling's device.
    fn both() -> Vec<Mute> {
        let hall = SilenceCfg {
            anchor: Anchor::Return { name: "PA".into() },
            path: None,
        };
        mutes_of(&[
            hall,
            a_track(
                "Ceiling",
                Some("devices[name=Utility] parameters[name=Mute]"),
            ),
        ])
        .unwrap()
    }

    fn ok(data: Value) -> Value {
        json!({"ok": true, "data": data})
    }

    fn no(error: &str) -> Value {
        json!({"ok": false, "error": error})
    }

    fn sees(muted: bool, sounds: bool) -> Seen {
        Seen { muted, sounds }
    }

    #[test]
    fn a_track_is_muted_by_its_mute_and_a_device_by_its_parameter() {
        let hall = "live_set return_tracks[name=PA]";
        let ceiling = "live_set tracks[name=Ceiling]";
        let knob = "live_set tracks[name=Ceiling] devices[name=Utility] parameters[name=Mute]";
        assert_eq!(
            look(&both()),
            [
                get(hall, "mute"),
                get(hall, "output_meter_level"),
                get(knob, "value"),
                get(ceiling, "output_meter_level"),
            ]
        );
        let write = |target: &str, prop: &str, value: Value| {
            json!({"target": target, "name": "set_prop",
                "args": {"prop": prop, "value": value}})
        };
        for (muted, number) in [(true, 1.0), (false, 0.0)] {
            assert_eq!(
                set(&both(), muted),
                [
                    write(hall, "mute", json!(muted)),
                    get(hall, "mute"),
                    write(knob, "value", json!(number)),
                    get(knob, "value"),
                ]
            );
        }
        assert!(mutes_of(&[a_track("Ceiling", Some("devices ("))]).is_err());
    }

    #[test]
    fn what_live_answers_is_whether_it_is_muted_and_heard() {
        let quiet = json!(live_value(-50.1));
        let loud = json!(live_value(-49.9));
        let slots = |a: Value, level: Value, b: Value| [ok(a), ok(level), ok(b), ok(json!(0.0))];
        for (a, level, b, wanted) in [
            (
                json!(false),
                &loud,
                json!(1.0),
                [sees(false, true), sees(true, false)],
            ),
            (
                json!(false),
                &quiet,
                json!(0.0),
                [sees(false, false), sees(false, false)],
            ),
            // A muted track's meter is of what does not go on.
            (
                json!(true),
                &loud,
                json!(0.0),
                [sees(true, false), sees(false, false)],
            ),
        ] {
            assert_eq!(seen(&slots(a, level.clone(), b), 2), wanted.map(Ok));
        }
        // Nobody knows whether it is silent.
        let slots = [ok(json!(false)), no("no meter")];
        assert_eq!(seen(&slots, 1), [Ok(sees(false, true))]);
        assert!(seen(&[ok(json!("x")), ok(json!(0.0))], 1)[0].is_err());
        // One that is not there says nothing of the other.
        let slots = [no("no such track"), no("no meter"), ok(json!(1.0))];
        assert_eq!(
            seen(&slots, 2),
            [Err("no such track".into()), Ok(sees(true, false))]
        );
        assert!(seen(&slots[2..], 2)[1].is_err(), "one is missing");
    }

    #[test]
    fn the_hall_is_silent_when_every_mute_says_so() {
        let (muted, open) = (Ok(sees(true, false)), Ok(sees(false, false)));
        let gone = Err("no such track".to_string());
        assert_eq!(is_silent(&[muted.clone(), muted.clone()]), Some(true));
        assert_eq!(is_silent(&[muted.clone(), open.clone()]), Some(false));
        assert_eq!(is_silent(&[gone.clone(), open]), Some(false));
        assert_eq!(is_silent(&[muted, gone]), None);
    }

    fn no_0() -> String {
        "mute 0 did not take it".into()
    }

    #[test]
    fn a_write_counts_when_it_reads_back() {
        let written = |a: Value, b: Value| [ok(Value::Null), ok(a), ok(Value::Null), ok(b)];
        let muted = written(json!(true), json!(1.0));
        assert_eq!(is_set(&muted, 2, true), [Ok(()), Ok(())]);
        assert_eq!(is_set(&muted[..2], 1, false), [Err(no_0())]);
        let half = written(json!(true), json!(0.0));
        assert_eq!(is_set(&half, 2, false), [Err(no_0()), Ok(())]);
        let refused = [no("not now"), ok(json!(true))];
        assert_eq!(is_set(&refused, 1, true), [Err("not now".into())]);
        let second = [ok(Value::Null), ok(json!(true)), no("gone"), ok(json!(1.0))];
        assert_eq!(is_set(&second, 2, true), [Ok(()), Err("gone".into())]);
    }

    #[test]
    fn only_what_the_hub_muted_and_nobody_opened_is_opened_again() {
        let mutes = both();
        let kept = Kept::of(&mutes, &[sees(false, true), sees(true, false)], 5);
        assert_eq!((kept.at_ms, &kept.open[..]), (5, &mutes[..1]));
        let kept = Kept::of(&mutes, &[sees(false, true), sees(false, false)], 5);
        assert_eq!(kept.open, mutes);
        let (muted, open) = (Ok(sees(true, false)), Ok(sees(false, true)));
        assert_eq!(
            kept.still(&[muted.clone(), muted.clone()]),
            (mutes.clone(), vec![])
        );
        assert_eq!(kept.still(&[open, muted]), (mutes[1..].to_vec(), vec![]));
        let gone = Err("no such track".to_string());
        let of_one = kept.still(&[gone, Ok(sees(true, false))]);
        assert_eq!(of_one, (mutes[1..].to_vec(), mutes[..1].to_vec()));
    }

    #[test]
    fn a_mixers_mutes_have_a_file_of_their_own() {
        let strip = SilenceCfg {
            anchor: Anchor::Strip { id: "pa".into() },
            path: None,
        };
        assert_eq!(file_of(&mutes_of(&[strip]).unwrap()), "voice-mixer.json");
        assert_eq!(file_of(&both()), "voice.json");
    }

    #[test]
    fn what_is_kept_is_read_again_and_grows_old() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("voice.json");
        assert_eq!(Kept::read(&path), None);
        let kept = Kept {
            at_ms: 1_000,
            open: both(),
        };
        kept.write(&path).unwrap();
        assert_eq!(Kept::read(&path), Some(kept.clone()));
        assert!(!kept.is_old(1_000 + LEFT_MS));
        assert!(kept.is_old(1_001 + LEFT_MS));
        Kept::forget(&path);
        assert!(!path.exists());
        std::fs::write(&path, "half").unwrap();
        assert_eq!(Kept::read(&path), None);
        assert!(!path.exists(), "nobody can act on it");
    }
}
