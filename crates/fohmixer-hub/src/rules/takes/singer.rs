//! Who sings on which helper track (#374). A take belongs to a microphone:
//! a singer is recorded by the helper track that has the microphone of the
//! singer's vocal track, its own pair's or another's. So two singers can
//! change microphones and nothing is written to Live: one change of a
//! track's input holds the whole Live for about five seconds (measured on
//! the PC, 1.1.2027), and with it every fader of the mixer.

use super::track::{Mic, Ready};
use super::{Act, Checked, Run, Takes};

/// A singer while takes run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Singer {
    pub(super) pair: usize,
    /// The helper track that records the voice (its place in the list).
    pub(super) helper: usize,
    /// Whether the vocal track was unmuted at any time in the takes.
    pub(super) open: bool,
    /// The microphone both tracks had when the takes began.
    pub(super) mic: Mic,
    /// Whether one of them was read with another input since.
    pub(super) moved: bool,
    /// Whether one of them got another input that is not read yet.
    pub(super) unread: bool,
}

impl Run {
    /// The helper track that records the pair's singer.
    pub(super) fn recorder(&self, pair: usize) -> Option<usize> {
        let singer = self.singers.iter().find(|s| s.pair == pair);
        singer.map(|s| s.helper)
    }

    /// The tracks of the pairs were read, in their order.
    pub(super) fn inputs_read(&mut self, read: &[Checked]) {
        for singer in &mut self.singers {
            singer.unread = false;
            let vocal = read.get(singer.pair).map(|r| &r.vocal);
            let helper = read.get(singer.helper).map(|r| &r.mic);
            for mic in [vocal, helper].into_iter().flatten() {
                singer.moved |= mic.as_ref() != Ok(&singer.mic);
            }
        }
    }

    /// Whether a helper's running take holds another microphone than at its
    /// beginning, or one of its singers went to another. A change that the
    /// end of the takes came before counts: a song ends as the next begins.
    pub(super) fn moved_on(&self, helper: usize) -> bool {
        let mut on = self.singers.iter().filter(|s| s.helper == helper);
        on.any(|s| s.moved || s.unread)
    }
}

impl Takes {
    /// One of a pair's two tracks got another input, or its first is heard:
    /// both are read before the next takes begin, also without a stop.
    pub fn input_changed(&mut self, pair: usize) -> Vec<Act> {
        if let Some(helper) = self.helpers.get_mut(pair) {
            helper.vocal_mic = None;
        }
        for singer in self.run.iter_mut().flat_map(|run| &mut run.singers) {
            singer.unread |= singer.pair == pair || singer.helper == pair;
        }
        vec![Act::Check { after_ms: 0 }]
    }

    /// The `mute` of a pair's vocal track; one that is not known counts as
    /// open.
    pub fn vocal_mute(&mut self, pair: usize, mute: &Result<bool, String>) {
        let muted = *mute == Ok(true);
        if let Some(helper) = self.helpers.get_mut(pair) {
            helper.muted = muted;
        }
        for singer in self.run.iter_mut().flat_map(|run| &mut run.singers) {
            singer.open |= singer.pair == pair && !muted;
        }
    }

    #[cfg(test)]
    pub(crate) fn muted(&self, pair: usize) -> bool {
        self.helpers[pair].muted
    }

    /// The helper track that has the microphone of the pair's vocal track,
    /// the pair's own before another's; else why there is none.
    pub(super) fn recorder(&self, pair: usize) -> Result<usize, Ready> {
        let own = &self.helpers[pair];
        if let Err(why) = &own.track {
            return Err(Ready::No(why.clone()));
        }
        let mics: Option<Vec<_>> = self.helpers.iter().map(|h| h.mic.as_ref()).collect();
        let (Some(vocal), Some(mics)) = (&own.vocal_mic, mics) else {
            return Err(Ready::Unknown);
        };
        let vocal = vocal.as_ref().map_err(|why| Ready::No(why.clone()))?;
        let has = |i: &usize| mics[*i].as_ref() == Ok(vocal);
        let mut all = std::iter::once(pair).chain(0..mics.len());
        all.find(has).ok_or_else(|| {
            Ready::No(match mics[pair] {
                Ok(mic) => format!("its input {mic} is not the vocal track's {vocal}"),
                Err(why) => why.clone(),
            })
        })
    }

    /// Whether the pair's singer can be recorded now; `on`: whether the
    /// takes are switched on.
    pub(super) fn ready(&self, pair: usize, on: bool) -> Ready {
        match self.recorder(pair) {
            Ok(helper) => self.helpers[helper].ready(on),
            Err(why) => why,
        }
    }

    /// Why the pair's singer cannot be recorded, where that is known.
    pub(super) fn problem(&self, pair: usize, on: bool) -> Option<String> {
        match self.ready(pair, on) {
            Ready::No(why) => Some(why),
            Ready::Yes | Ready::Unknown => None,
        }
    }

    /// The singers to record now.
    pub(super) fn singers(&self) -> Vec<Singer> {
        (0..self.helpers.len())
            .filter(|pair| self.ready(*pair, true) == Ready::Yes)
            .filter_map(|pair| {
                Some(Singer {
                    pair,
                    helper: self.recorder(pair).ok()?,
                    open: !self.helpers[pair].muted,
                    mic: self.helpers[pair].vocal_mic.clone()?.ok()?,
                    moved: false,
                    unread: false,
                })
            })
            .collect()
    }

    /// The helper tracks whose microphone no vocal track of a pair has, with
    /// it: whoever sings into that one is not recorded. None while an input
    /// is not read.
    pub(super) fn spare(&self) -> Vec<String> {
        let vocals: Option<Vec<_>> = self.helpers.iter().map(|h| h.vocal_mic.as_ref()).collect();
        let Some(vocals) = vocals else {
            return Vec::new();
        };
        let named = self.helpers.iter().filter_map(|h| {
            let mic = h.mic.as_ref()?.as_ref().ok()?;
            let nobody = !vocals.iter().any(|vocal| vocal.as_ref() == Ok(mic));
            nobody.then(|| format!("{}: {mic}", h.name))
        });
        named.collect()
    }

    /// The helper track a pair's problem is about: the one that would record
    /// its singer, else the pair's own.
    pub(super) fn blamed(&self, pair: usize) -> &str {
        &self.helpers[self.recorder(pair).unwrap_or(pair)].name
    }

    /// The vocal tracks a helper's running take is of, in the records: the
    /// ones that were open in it, or all when none was. None while that is
    /// its own pair's alone.
    pub(super) fn sung_on(&self, helper: usize) -> Option<Vec<String>> {
        let run = self.run.as_ref()?;
        let on = || run.singers.iter().filter(move |s| s.helper == helper);
        let open = on().any(|s| s.open);
        let pairs: Vec<usize> = on().filter(|s| s.open == open).map(|s| s.pair).collect();
        let names = pairs.iter().map(|pair| self.helpers[*pair].vocal.clone());
        (pairs != [helper]).then(|| names.collect())
    }
}

#[cfg(test)]
#[path = "singer_tests.rs"]
mod tests;
