//! What the hub asks of a Live, read as a question to a mixer (#379): a
//! strip is `live_set strips[name=<id>]`, and its fader, mute, pan and
//! meters have the paths and properties a Live track's have, so the pages,
//! the subscription table and the setter need no second language. So have
//! dfb's module on it (#385), whose `Amount` is the device's own switch
//! here, and its Gates. What the module does (#393) a Live has no word for:
//! it is the module's `does`. Anything else a mixer that is no Live does not have.

use fohmixer_proto::dfb::{AMOUNT, DEVICE, DEVICE_ON, GATE};
use fohmixer_proto::path::LomPath;

/// A value of a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    /// Its id, as its `name`: what a path selects it by.
    Id,
    Fader,
    Mute,
    Pan,
    /// Its meters: the first channel, the second, the louder of all.
    Left,
    Right,
    Loudest,
    /// Its devices: their names, and how to open one where its window is on
    /// this computer ([`super::window`]).
    Devices,
    /// The switch of dfb's module.
    Dfb,
    /// What that module does, where it is a part of the mixer.
    Does,
    /// The switch of all its Gates.
    Gates,
}

/// What a path and a property name at a mixer.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Word {
    /// The name of what it has set up, as a Live's set has one.
    Name,
    /// The list of its strips.
    Strips,
    /// The id of the strip at a place of the list.
    At(usize),
    /// A value of the strip with this id.
    Of(String, Part),
}

impl Word {
    /// The word of a path's text and a property; none when a mixer has no
    /// such thing.
    pub fn parse(target: &str, prop: &str) -> Option<Self> {
        let path = LomPath::parse(target).ok()?;
        if path.root != "live_set" {
            return None;
        }
        let Some((strip, rest)) = path.steps.split_first() else {
            return match prop {
                "name" => Some(Self::Name),
                "strips" => Some(Self::Strips),
                _ => None,
            };
        };
        if strip.attr != "strips" {
            return None;
        }
        let rest: Vec<(&str, Option<&str>)> = rest
            .iter()
            .map(|step| (step.index.is_none()).then_some((&*step.attr, step.name.as_deref())))
            .collect::<Option<_>>()?;
        let part = match (rest.as_slice(), prop) {
            ([], "name") => Part::Id,
            ([], "mute") => Part::Mute,
            ([], "output_meter_left") => Part::Left,
            ([], "output_meter_right") => Part::Right,
            ([], "output_meter_level") => Part::Loudest,
            ([], "devices") => Part::Devices,
            ([("mixer_device", None), ("volume", None)], "value") => Part::Fader,
            ([("mixer_device", None), ("panning", None)], "value") => Part::Pan,
            ([("devices", Some(DEVICE))], "does") => Part::Does,
            ([("devices", Some(device)), ("parameters", Some(parameter))], "value") => {
                match (*device, *parameter) {
                    (DEVICE, AMOUNT) => Part::Dfb,
                    (GATE, DEVICE_ON) => Part::Gates,
                    _ => return None,
                }
            }
            _ => return None,
        };
        match (&strip.name, strip.index, part) {
            (Some(id), _, part) => Some(Self::Of(id.clone(), part)),
            (None, Some(place), Part::Id) => Some(Self::At(usize::try_from(place).ok()?)),
            _ => None,
        }
    }

    /// The listener's key as a Live's script makes one: an object and a
    /// property with the last `.` between them, where the subscription
    /// table has them apart again to remove it.
    pub fn key(&self) -> String {
        match self {
            Self::Name => "set.name".to_string(),
            Self::Strips => "set.strips".to_string(),
            Self::At(place) => format!("place {place}.name"),
            Self::Of(id, part) => {
                let (object, prop) = match part {
                    Part::Id => ("strip", "name"),
                    Part::Fader => ("fader", "value"),
                    Part::Mute => ("strip", "mute"),
                    Part::Pan => ("pan", "value"),
                    Part::Left => ("strip", "output_meter_left"),
                    Part::Right => ("strip", "output_meter_right"),
                    Part::Loudest => ("strip", "output_meter_level"),
                    Part::Devices => ("strip", "devices"),
                    Part::Dfb => ("dfb", "value"),
                    Part::Does => ("dfb", "does"),
                    Part::Gates => ("gates", "value"),
                };
                format!("{object} {id}.{prop}")
            }
        }
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
