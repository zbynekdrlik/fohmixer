//! What a surface plays into a strip, heard as a real mixer hears it: one
//! sample after the other, by the clock.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::time::{Instant, interval};
use wstack_mixer::PlayEnd;
use wstack_mixer::serve::{Fed, PlayStep};

use crate::lock;

/// One playing of a surface.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Played {
    pub strip: String,
    pub by: String,
    /// The number of its first sample.
    pub first: Option<u64>,
    /// What was heard, the channels of a moment beside each other.
    pub heard: Vec<f32>,
    /// None as long as it goes.
    pub end: Option<PlayEnd>,
}

/// Plays it to its end, and keeps it in `all`.
pub(crate) async fn hear(step: PlayStep, all: Arc<Mutex<Vec<Played>>>) {
    let wanted = step.wanted().clone();
    let (a_second, channels) = (f64::from(wanted.rate), usize::from(wanted.channels));
    let feed = step.started();
    let at = {
        let mut all = lock(&all);
        all.push(Played {
            strip: wanted.strip,
            by: wanted.by,
            ..Played::default()
        });
        all.len() - 1
    };
    let change = |change: &mut dyn FnMut(&mut Played)| {
        change(&mut lock(&all)[at]);
    };
    let mut waits = VecDeque::new();
    let (mut began, mut moments, mut first) = (None, 0, 0);
    let mut every = interval(Duration::from_millis(5));
    let end = loop {
        every.tick().await;
        let end = loop {
            match feed.take() {
                Fed::Sound(sound) => {
                    if began.is_none() {
                        (began, first) = (Some(Instant::now()), sound.first);
                        change(&mut |played| played.first = Some(first));
                    }
                    waits.extend(sound.samples);
                }
                Fed::Hole(moments) => waits.extend(vec![0.0; moments as usize * channels]),
                Fed::Nothing => break None,
                Fed::End(end) => break Some(end),
            }
        };
        if end.as_ref().is_some_and(|end| *end != PlayEnd::Finished) {
            break end;
        }
        let Some(began): Option<Instant> = began else {
            continue;
        };
        let due = (began.elapsed().as_secs_f64() * a_second) as usize;
        let now = (due - moments).min(waits.len() / channels);
        let sound: Vec<f32> = waits.drain(..now * channels).collect();
        moments += now;
        change(&mut |played| played.heard.extend(&sound));
        feed.heard(first + moments as u64);
        if end.is_some() && waits.is_empty() {
            break end;
        }
    };
    change(&mut |played| played.end.clone_from(&end));
}
