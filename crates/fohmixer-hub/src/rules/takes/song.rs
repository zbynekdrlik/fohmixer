//! The takes' songs and the playhead (#299).

use fohmixer_proto::songmap::SongMap;

/// A playhead at most this far before a song's start is in that song.
pub const LEAD_BEATS: f64 = 8.0;
/// A playhead this far past where the tempo puts it jumped forward: well
/// above what a late tick of Live or a slow turn of the hub makes.
pub const JUMP_BEATS: f64 = 2.0;
/// A playhead this far back jumped back.
pub const BACK_BEATS: f64 = 0.25;
/// A playhead this far off its [`Line`] may have jumped by less than a jump's
/// size: above what a listener's step (~30 a second) makes.
pub const OFF_BEATS: f64 = 0.1;
/// How many heard places in a row behind the line count as a jump back: a
/// single one is only told late.
pub const LATE: u32 = 5;
/// Live's fastest tempo, taken while the tempo is not known.
pub const FASTEST: f64 = 999.0;

/// A song of the song map: its number and name, its first beat, its end.
#[derive(Debug, Clone, PartialEq)]
pub struct Song {
    pub name: String,
    pub start: f64,
    pub end: f64,
}

impl Song {
    /// Whether a run of this song's takes goes on at `pos`.
    pub(super) fn holds(&self, pos: f64) -> bool {
        pos >= self.start - LEAD_BEATS && pos < self.end
    }
}

/// The map's songs. One that never ended (a missing `SONG END`) lasts until
/// the next one starts.
pub fn songs_of(map: &SongMap) -> Vec<Song> {
    let next = |after: f64| {
        map.spans
            .iter()
            .map(|s| s.start)
            .filter(|start| *start > after)
            .fold(f64::INFINITY, f64::min)
    };
    map.spans
        .iter()
        .map(|span| Song {
            name: format!("{:03} {}", span.number, span.name)
                .trim_end()
                .to_string(),
            start: span.start,
            end: span.end.unwrap_or_else(|| next(span.start)),
        })
        .collect()
}

/// The song at `pos`: the one that starts within [`LEAD_BEATS`], else the
/// one around it.
pub fn song_at(songs: &[Song], pos: f64) -> Option<&Song> {
    songs
        .iter()
        .filter(|s| s.start > pos && s.start - pos <= LEAD_BEATS)
        .min_by(|a, b| a.start.total_cmp(&b.start))
        .or_else(|| songs.iter().find(|s| s.start <= pos && pos < s.end))
}

/// Whether the playhead jumped from `was` to `pos` in `ms` at `tempo`.
pub fn jumped(was: f64, pos: f64, ms: f64, tempo: Option<f64>) -> bool {
    let on = ms.max(0.0) * tempo.unwrap_or(FASTEST) / 60_000.0;
    pos < was - BACK_BEATS || pos > was + on + JUMP_BEATS
}

/// The playhead heard against the hub's clock: what is told late lies behind
/// the line, nothing but a jump lies before it.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Line {
    /// How far the playhead is ahead of the tempo since the line began, and
    /// the most it was.
    ahead: f64,
    most: f64,
    /// Places in a row more than [`OFF_BEATS`] behind it.
    late: u32,
}

impl Line {
    /// The playhead moved by `moved` beats while the tempo makes `due`; how
    /// far it is off, when that may be a small jump. The line begins anew
    /// there.
    pub(super) fn step(&mut self, moved: f64, due: f64) -> Option<f64> {
        self.ahead += moved - due;
        let off = self.ahead - self.most;
        self.late = if off < -OFF_BEATS { self.late + 1 } else { 0 };
        if off > OFF_BEATS || moved < -OFF_BEATS || self.late == LATE {
            *self = Self::default();
            return Some(off);
        }
        self.most = self.most.max(self.ahead);
        None
    }

    /// A look found a take where it was: the line begins anew, so the drift
    /// of two clocks never adds up.
    pub(super) fn proved(&mut self) {
        if self.late == 0 {
            *self = Self::default();
        }
    }
}

#[cfg(test)]
#[path = "song_tests.rs"]
pub(super) mod tests;
