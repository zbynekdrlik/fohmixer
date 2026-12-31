//! The takes' commands to Live and what their answers say (#299), pure.

use std::collections::BTreeSet;

use serde_json::{Value, json};

use super::super::claps::SONG_TIME;
use super::super::lufs::mute_of;
use super::super::markers::TRACKS;
use super::SONG;
use crate::eq::walk::{answered, get, refused};
use crate::rules::takes::{Input, SPREAD_MAX, Seen, Shot, same_input};

/// The LOM path of track `index`, and of a slot on it.
pub(super) fn track_target(index: u32) -> String {
    format!("{SONG} {TRACKS} {index}")
}

pub(super) fn slot_target(track: u32, slot: u32) -> String {
    format!("{} clip_slots {slot}", track_target(track))
}

/// Live's quantization "none" as a call's argument.
pub(in crate::router) fn unquantized() -> Value {
    json!({"$enum": "Live.Song.Quantization.q_no_q"})
}

/// The commands of one shot, and their count.
pub(super) const SHOT: usize = 3;

/// The fire of `shots`: before each one whether Live plays (the script may
/// run a batch over several of Live's ticks, and a slot fired while Live
/// stands starts it), its slot's `has_clip`, then the fire.
pub(super) fn fire_commands(shots: &[Shot]) -> Vec<Value> {
    let mut commands = Vec::new();
    for shot in shots {
        commands.push(get(SONG, "is_playing"));
        let slot = slot_target(shot.track, shot.slot);
        commands.push(get(&slot, "has_clip"));
        commands.push(json!({"target": slot, "name": "fire",
            "args": {"launch_quantization": unquantized(), "force_legato": false}}));
    }
    commands
}

/// A fire's answers: whether Live played at every shot (false: a slot was
/// fired while it stood, which started it; none: not known), and each
/// slot's `has_clip` or why it was not fired.
pub(super) fn fire_answers(
    shots: usize,
    slots: &[Value],
) -> (Option<bool>, Vec<Result<bool, String>>) {
    let flag = |slot: &Value| answered(slot).and_then(mute_of);
    let started = |of: &[Value]| flag(&of[0]) == Some(false) && refused(of.get(2)).is_none();
    let played = if slots.chunks(SHOT).any(started) {
        Some(false)
    } else {
        slots.first().and_then(flag).map(|_| true)
    };
    let each = slots
        .chunks(SHOT)
        .map(|of| {
            if let Some(why) = of.iter().find_map(|slot| refused(Some(slot))) {
                return Err(why);
            }
            Ok(of.get(1).and_then(flag) == Some(true))
        })
        .chain(std::iter::repeat_with(|| Err("no answer".to_string())))
        .take(shots)
        .collect();
    (played, each)
}

/// The end of a track's clips, without quantization.
pub(super) fn stop_command(track: u32) -> Value {
    json!({"target": track_target(track), "name": "stop_all_clips", "args": [false]})
}

/// Arms these tracks, or disarms them, and reads each one back.
pub(super) fn arm_commands(tracks: &[(usize, u32)], on: bool) -> Vec<Value> {
    let each = |(_, track): &(usize, u32)| {
        let track = track_target(*track);
        let set = json!({"target": track, "name": "set_prop",
            "args": {"prop": "arm", "value": on}});
        [set, get(&track, "arm")]
    };
    tracks.iter().flat_map(each).collect()
}

/// Its answers: each track's arm read back, or why it was refused.
pub(super) fn arm_answers(tracks: usize, slots: &[Value]) -> Vec<Result<bool, String>> {
    slots
        .chunks(2)
        .map(|of| match of.iter().find_map(|slot| refused(Some(slot))) {
            Some(why) => Err(why),
            None => of
                .get(1)
                .and_then(answered)
                .and_then(mute_of)
                .ok_or_else(|| "its arm did not read".to_string()),
        })
        .chain(std::iter::repeat_with(|| Err("no answer".to_string())))
        .take(tracks)
        .collect()
}

/// The props a look reads of each slot's clip after its position.
const CLIP_PROPS: [&str; 2] = ["is_recording", "is_playing"];
/// The commands of one slot's look.
const LOOK: usize = 3 + CLIP_PROPS.len();

/// A look at `shots`: whether Live plays, its Back to Arrangement, then per
/// slot the song time, the clip's position and the song time again: a
/// take's start is their difference, so all must be of one of Live's ticks,
/// and the script may run a batch over several.
pub(super) fn look_commands(shots: &[Shot]) -> Vec<Value> {
    let mut commands = vec![get(SONG, "is_playing"), get(SONG, "back_to_arranger")];
    for shot in shots {
        let clip = format!("{} clip", slot_target(shot.track, shot.slot));
        commands.push(get(SONG, SONG_TIME));
        commands.push(get(&clip, "playing_position"));
        commands.push(get(SONG, SONG_TIME));
        commands.extend(CLIP_PROPS.iter().map(|prop| get(&clip, prop)));
    }
    commands
}

/// The song time by its reads before and after the position; none when it
/// went on between them.
pub(super) fn one_time(before: Option<f64>, after: Option<f64>) -> Option<f64> {
    let (before, after) = (before?, after?);
    ((after - before).abs() <= SPREAD_MAX).then_some(before)
}

/// A look's answers: whether Live played, its Back to Arrangement, each
/// slot's.
pub(super) fn look_answers(slots: &[Value]) -> (Option<bool>, Option<bool>, Vec<Seen>) {
    let flag = |slot: Option<&Value>| slot.and_then(answered).and_then(mute_of);
    let number = |slot: Option<&Value>| slot.and_then(answered).and_then(Value::as_f64);
    let seen = slots
        .get(2..)
        .unwrap_or_default()
        .chunks(LOOK)
        .map(|of| Seen {
            time: one_time(number(of.first()), number(of.get(2))),
            position: number(of.get(1)),
            recording: flag(of.get(3)),
            playing: flag(of.get(4)),
        })
        .collect();
    (flag(slots.first()), flag(slots.get(1)), seen)
}

/// The two boxes of a track's input.
pub(super) const INPUT: [&str; 2] = ["input_routing_type", "input_routing_channel"];

/// The reads of a track's input: its type's and its channel's name.
pub(super) fn input_reads(track: u32) -> [Value; 2] {
    let track = track_target(track);
    INPUT.map(|box_| get(&format!("{track} {box_}"), "display_name"))
}

/// A track's input by its two reads.
pub(super) fn input_of(slots: &[Value]) -> Result<(&str, &str), String> {
    let text = |i: usize| {
        slots
            .get(i)
            .and_then(answered)
            .and_then(Value::as_str)
            .ok_or_else(|| {
                format!(
                    "its input did not read: {}",
                    refused(slots.get(i)).unwrap_or_else(|| "no name".to_string())
                )
            })
    };
    Ok((text(0)?, text(1)?))
}

/// A helper's input against its vocal track's by the four reads of both
/// ([`input_reads`]); `vocal`: why it has no vocal track, if so.
pub(super) fn input_against(slots: &[Value], vocal: Result<(), String>) -> Input {
    let of = |from: usize| input_of(slots.get(from..from + 2).unwrap_or_default());
    let vocal = vocal.and_then(|()| of(2).map_err(|why| format!("the vocal track: {why}")));
    match (of(0), vocal) {
        (Ok(helper), Ok(vocal)) => {
            same_input(helper, vocal).map_or_else(Input::Other, |()| Input::Same)
        }
        (Err(why), _) | (_, Err(why)) => Input::Failed(why),
    }
}

/// The commands of one helper's [`follow_commands`].
const FOLLOW: usize = 6;

/// Gives each helper track its vocal track's input (`tracks`: the helper's
/// index and the vocal's): Live takes the vocal track's own routing objects.
/// Then both are read back.
pub(super) fn follow_commands(tracks: &[(u32, u32)]) -> Vec<Value> {
    let each = |(helper, vocal): &(u32, u32)| {
        let from = track_target(*vocal);
        let set = |box_: &str| {
            json!({"target": track_target(*helper), "name": "set_prop",
                "args": {"prop": box_, "value": {"path": format!("{from} {box_}")}}})
        };
        let mut commands = Vec::from(INPUT.map(set));
        commands.extend(input_reads(*helper));
        commands.extend(input_reads(*vocal));
        commands
    };
    tracks.iter().flat_map(each).collect()
}

/// Its answers: whether each helper has the vocal track's input now.
pub(super) fn follow_answers(tracks: usize, slots: &[Value]) -> Vec<Result<(), String>> {
    slots
        .chunks(FOLLOW)
        .map(|of| {
            if let Some(why) = of.iter().find_map(|slot| refused(Some(slot))) {
                return Err(why);
            }
            match input_against(of.get(INPUT.len()..).unwrap_or_default(), Ok(())) {
                Input::Same => Ok(()),
                Input::Other(why) | Input::Failed(why) => Err(why),
            }
        })
        .chain(std::iter::repeat_with(|| Err("no answer".to_string())))
        .take(tracks)
        .collect()
}

/// A check's first call of one pair: the helper's input, the vocal's, the
/// slot that plays and (`slots`) the slots' list.
pub(super) fn pair_reads(helper: u32, vocal: u32, slots: bool) -> Vec<Value> {
    let mut reads = Vec::from(input_reads(helper));
    reads.extend(input_reads(vocal));
    reads.push(get(&track_target(helper), "playing_slot_index"));
    if slots {
        reads.push(get(&track_target(helper), "clip_slots"));
    }
    reads
}

/// The slots of a track whose `has_clip` read false.
pub(super) fn empty_of(slots: &[Value]) -> BTreeSet<u32> {
    (0_u32..)
        .zip(slots)
        .filter(|(_, slot)| answered(slot).and_then(mute_of) == Some(false))
        .map(|(index, _)| index)
        .collect()
}
