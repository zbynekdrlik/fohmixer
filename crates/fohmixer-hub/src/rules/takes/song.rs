//! The takes' songs and the playhead (#299).

use fohmixer_proto::songmap::SongMap;

/// A playhead at most this far before a song's start is in that song.
pub const LEAD_BEATS: f64 = 8.0;
/// A playhead this far past where the tempo puts it jumped forward: well
/// above what a late tick of Live or a slow turn of the hub makes.
pub const JUMP_BEATS: f64 = 2.0;
/// A playhead this far back jumped back.
pub const BACK_BEATS: f64 = 0.25;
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

#[cfg(test)]
#[path = "song_tests.rs"]
pub(super) mod tests;
