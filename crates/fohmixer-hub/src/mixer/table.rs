//! What the hub listens to at a mixer (#379), and the mixer's words of it:
//! dB as Live's volume with a display text, peaks as Live's meter values.
//!
//! - **A listener** is a [`Word`]; its first value is the answer to the
//!   `add_listener`, later ones come as a push ([`Table::news`]) when they
//!   differ from the one told last.
//! - **A value the mixer does not know** (not yet, or it failed) ends its
//!   listener with the reason, as a Live's object that is gone does. The
//!   subscription table asks for a strip again when the list of strips
//!   changes, so once such a value is known the list is told again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use fohmixer_proto::dfb::{DEVICE, GATE, InMixer, TAKES_DB};
use fohmixer_proto::meter::live_value;
use fohmixer_proto::volume::{value2db, volume_at};
use serde_json::{Value as Json, json};
use wstack_mixer::{DeviceState, Level, Now, Range, State, Strip, Value, What, Write};

use super::window;
use super::words::{Part, Word};
use crate::live::LiveValue;

/// A value as a Live says it, and its display text.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub value: Json,
    pub display: Option<String>,
}

impl Told {
    fn plain(value: impl Into<Json>) -> Self {
        Self {
            value: value.into(),
            display: None,
        }
    }
}

/// A fader's display text, as Live writes one.
pub fn level_text(level: Level) -> String {
    match level {
        Level::Db(db) => format!("{db:.2} dB"),
        Level::Down => "-inf dB".to_string(),
    }
}

/// A pan's display text, as Live writes one: `C`, `25L`, `50R`.
pub fn pan_text(pan: f64) -> String {
    let amount = (pan.abs() * 50.0).round();
    if amount == 0.0 {
        return "C".to_string();
    }
    format!("{amount}{}", if pan.is_sign_negative() { 'L' } else { 'R' })
}

/// The level a volume (0..1) asks of a fader with this range, to a
/// thousandth of a dB.
pub fn level_of(volume: f64, range: Range) -> Level {
    let db = (value2db(volume.clamp(0.0, 1.0)) * 1000.0).round() / 1000.0;
    if db < range.min {
        Level::Down
    } else {
        Level::Db(db.min(range.max))
    }
}

/// What the mixer knows of a value.
fn known<T: Copy>(value: Option<&Value<T>>, what: &str) -> Result<T, String> {
    match value {
        Some(Value::Is { is, .. }) => Ok(*is),
        Some(Value::Unknown) => Err(format!("its {what} is not known yet")),
        Some(Value::Failed(why)) => Err(format!("its {what} is not known: {why}")),
        None => Err(format!("it has no {what}")),
    }
}

/// The ids of a strip's devices with this name.
fn named<'a>(strip: &'a Strip, name: &'a str) -> impl Iterator<Item = &'a str> {
    let devices = strip
        .devices
        .iter()
        .filter(move |device| device.name == name);
    devices.map(|device| &*device.id)
}

fn no_device(strip: &Strip, name: &str) -> String {
    format!("the strip {:?} has no device {name:?}", strip.id)
}

/// Whether all devices of this name are on, as Live says a switch.
fn switched(strip: &Strip, now: Option<&Now>, name: &str) -> Result<f64, String> {
    let mut on = None;
    for id in named(strip, name) {
        let device = now.and_then(|now| now.devices.get(id));
        on = Some(known(device.map(|device| &device.on), name)? && on.unwrap_or(true));
    }
    on.map(|on| f64::from(u8::from(on)))
        .ok_or_else(|| no_device(strip, name))
}

/// What dfb's module of this strip does ([`InMixer`]); null for a plug-in,
/// which says it in a file of its own. The list tells them apart, so it is
/// known while the module only starts too.
fn does(strip: &Strip, now: Option<&Now>) -> Result<Json, String> {
    let module = strip.devices.iter().find(|device| device.name == DEVICE);
    let module = module.ok_or_else(|| no_device(strip, DEVICE))?;
    if module.values.iter().all(|value| value.id != TAKES_DB) {
        return Ok(Json::Null);
    }
    let now = now.and_then(|now| now.devices.get(&module.id));
    let said = now.map_or_else(InMixer::default, |now| match &now.state {
        DeviceState::Runs => InMixer {
            does: now.does.clone(),
            takes_db: now.values.get(TAKES_DB).and_then(Value::get).copied(),
            passed_by: None,
        },
        DeviceState::PassedBy(why) => InMixer {
            passed_by: Some(why.clone()),
            ..InMixer::default()
        },
        DeviceState::Starts | DeviceState::Other => InMixer::default(),
    });
    Ok(json!(said))
}

/// The state of a mixer, its peaks, and what the hub listens to.
#[derive(Debug, Default)]
pub struct Table {
    state: Arc<State>,
    /// The peaks of each channel of each strip, and the version of the list
    /// they go by.
    peaks: (u64, Vec<f32>),
    /// What is listened to, by its key, and what was told of it last.
    listened: BTreeMap<String, (Word, Told)>,
    /// What was asked for of a strip that is there and not known.
    missing: BTreeSet<Word>,
    /// Its plug-ins' windows open on this computer, so its devices are told
    /// as what has one.
    windows: bool,
}

impl Table {
    pub fn with_windows(windows: bool) -> Self {
        Self {
            windows,
            ..Self::default()
        }
    }

    pub fn has_windows(&self) -> bool {
        self.windows
    }

    /// The mixer's state now.
    pub fn see(&mut self, state: Arc<State>) {
        self.state = state;
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    /// Its peaks now (none: nothing is heard of them).
    pub fn hear(&mut self, list: u64, peaks: Vec<f32>) {
        self.peaks = (list, peaks);
    }

    /// The connection is gone, and the listeners with it.
    pub fn forget(&mut self) {
        self.listened.clear();
        self.missing.clear();
        self.peaks.1.clear();
    }

    fn strip(&self, id: &str) -> Result<&Strip, String> {
        let strip = self.state.strips.iter().find(|strip| strip.id == id);
        strip.ok_or_else(|| format!("the mixer has no strip {id:?}"))
    }

    /// The peaks of a strip's channels in dBFS.
    fn peaks(&self, id: &str) -> &[f32] {
        let (list, peaks) = &self.peaks;
        let of = |strip: &Strip| usize::from(strip.channels);
        let strips = self.state.strips.iter();
        let before: usize = strips.take_while(|strip| strip.id != id).map(of).sum();
        let channels = self.strip(id).map_or(0, of);
        if *list == self.state.mixer.set_up.version {
            peaks.get(before..before + channels).unwrap_or_default()
        } else {
            &[]
        }
    }

    /// What the mixer says to this word now.
    pub fn value(&self, word: &Word) -> Result<Told, String> {
        let (id, part) = match word {
            Word::Name => return Ok(Told::plain(self.state.mixer.set_up.name.clone())),
            Word::Strips => {
                let ids: Vec<&str> = self.state.strips.iter().map(|s| &*s.id).collect();
                return Ok(Told::plain(ids));
            }
            Word::At(place) => {
                let strip = self.state.strips.get(*place);
                let strip = strip.ok_or_else(|| format!("the mixer has no strip at {place}"))?;
                return Ok(Told::plain(strip.id.clone()));
            }
            Word::Of(id, part) => (id, *part),
        };
        let strip = self.strip(id)?;
        let now = self.state.at.get(id);
        let meter =
            |peak: Option<&f32>| Told::plain(peak.map_or(0.0, |db| live_value((*db).into())));
        let peaks = self.peaks(id);
        Ok(match part {
            Part::Id => Told::plain(id.clone()),
            Part::Fader => {
                let level = known(now.and_then(|now| now.fader.as_ref()), "fader")?;
                let volume = match level {
                    Level::Db(db) => volume_at(db),
                    Level::Down => 0.0,
                };
                Told {
                    value: volume.into(),
                    display: Some(level_text(level)),
                }
            }
            Part::Mute => Told::plain(known(now.and_then(|now| now.mute.as_ref()), "mute")?),
            // Every track of a Live has one, so a page asks for it.
            Part::Pan if strip.can.pan.is_none() => Told::plain(Json::Null),
            Part::Pan => {
                let pan = known(now.and_then(|now| now.pan.as_ref()), "pan")?;
                Told {
                    value: pan.into(),
                    display: Some(pan_text(pan)),
                }
            }
            Part::Left => meter(peaks.first()),
            // One channel is heard on both sides.
            Part::Right => meter(peaks.get(1).or(peaks.first())),
            Part::Loudest => meter(peaks.iter().max_by(|a, b| a.total_cmp(b))),
            Part::Devices if self.windows => Told::plain(window::list(id, &strip.devices)),
            Part::Devices => {
                let names = strip.devices.iter().map(|d| json!({"name": d.name}));
                Told::plain(names.collect::<Vec<_>>())
            }
            Part::Dfb => Told::plain(switched(strip, now, DEVICE)?),
            Part::Does => Told::plain(does(strip, now)?),
            Part::Gates => Told::plain(switched(strip, now, GATE)?),
        })
    }

    /// What who asks once gets: as [`Table::value`], but of a strip whose
    /// peaks are not heard nobody can say that it is silent. A page's meter
    /// falls then.
    pub fn read(&self, word: &Word) -> Result<Told, String> {
        if let Word::Of(id, Part::Left | Part::Right | Part::Loudest) = word
            && self.strip(id).is_ok()
            && self.peaks(id).is_empty()
        {
            return Err("its meters are not heard now".to_string());
        }
        self.value(word)
    }

    /// Listens to a word: the answer of an `add_listener`.
    pub fn listen(&mut self, word: Word) -> Result<Json, String> {
        let told = match self.value(&word) {
            Ok(told) => told,
            Err(why) => {
                self.miss(word);
                return Err(why);
            }
        };
        let key = word.key();
        let data = json!({"key": key, "value": told.value, "display": told.display});
        self.listened.insert(key, (word, told));
        Ok(data)
    }

    /// Ends the listener with this key.
    pub fn unlisten(&mut self, key: &str) {
        self.listened.remove(key);
    }

    /// A value is not known. Of a strip that is not there the list says it
    /// when it comes.
    fn miss(&mut self, word: Word) {
        if let Word::Of(id, _) = &word
            && self.strip(id).is_ok()
        {
            self.missing.insert(word);
        }
    }

    /// The values that changed since they were told.
    pub fn news(&mut self) -> Vec<LiveValue> {
        let mut news = Vec::new();
        let mut gone = Vec::new();
        for (key, (word, last)) in &self.listened {
            match self.value(word) {
                Ok(told) if told == *last => {}
                Ok(told) => news.push((key.clone(), told)),
                Err(why) => gone.push((key.clone(), why)),
            }
        }
        // What was missed is there: the strips are asked for again.
        let found = self.missing.iter().any(|word| self.value(word).is_ok());
        let list = Word::Strips.key();
        if found {
            self.missing.clear();
            if let Some((_, told)) = self.listened.get(&list)
                && news.iter().all(|(key, _)| *key != list)
            {
                news.push((list, told.clone()));
            }
        }
        for (key, told) in &news {
            if let Some((_, last)) = self.listened.get_mut(key) {
                last.clone_from(told);
            }
        }
        let mut said: Vec<LiveValue> = Vec::new();
        for (key, why) in gone {
            if let Some((word, _)) = self.listened.remove(&key) {
                self.miss(word);
            }
            said.push(LiveValue {
                key,
                value: Json::Null,
                display: None,
                error: Some(why),
            });
        }
        said.extend(news.into_iter().map(|(key, told)| LiveValue {
            key,
            value: told.value,
            display: told.display,
            error: None,
        }));
        said
    }

    /// The writes a `set_prop` asks for, of a strip without a Gate none; why
    /// not, for a value that no surface can write here.
    pub fn write(&self, word: &Word, value: &Json) -> Result<Vec<Write>, String> {
        let Word::Of(id, part) = word else {
            return Err("that cannot be written at a mixer".to_string());
        };
        let strip = self.strip(id)?;
        let can = &strip.can;
        let number = || {
            value
                .as_f64()
                .ok_or_else(|| format!("{value} is no number"))
        };
        let none = |what: &str| format!("the strip {id:?} has no {what}");
        let all = |name: &str| -> Result<Vec<Write>, String> {
            let on = number()? > 0.0;
            let switch = |device: &str| Write {
                strip: id.clone(),
                what: What::Device {
                    device: device.to_string(),
                    on,
                },
            };
            Ok(named(strip, name).map(switch).collect())
        };
        let what = match part {
            Part::Gates => return all(GATE),
            Part::Dfb => {
                let writes = all(DEVICE)?;
                return if writes.is_empty() {
                    Err(no_device(strip, DEVICE))
                } else {
                    Ok(writes)
                };
            }
            Part::Fader => {
                let range = can.fader.ok_or_else(|| none("fader"))?;
                What::Fader(level_of(number()?, range))
            }
            Part::Pan => {
                let range = can.pan.ok_or_else(|| none("pan"))?;
                What::Pan(number()?.clamp(range.min, range.max))
            }
            Part::Mute => {
                can.mute.ok_or_else(|| none("mute"))?;
                let mute = value.as_bool();
                What::Mute(mute.ok_or_else(|| format!("{value} is neither true nor false"))?)
            }
            _ => return Err("that cannot be written at a mixer".to_string()),
        };
        Ok(vec![Write {
            strip: id.clone(),
            what,
        }])
    }
}

#[cfg(test)]
#[path = "table_tests.rs"]
mod tests;
