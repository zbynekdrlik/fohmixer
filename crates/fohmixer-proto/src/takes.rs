//! The vocal takes in Session slots (#299): what the hub's rule
//! (`rules/takes.rs` of the hub) says in `/api/status`, and the name it
//! gives a take, which is all a later placing in the arrangement needs.

use serde::{Deserialize, Serialize};

/// The word at the end of a take's name whose start is not sure.
pub const UNSURE: &str = "unsure";

/// A take's name: the song, `@` and the take's start in beats at full
/// precision (the shortest text that reads back as the same number), `?`
/// when no start could be read, and [`UNSURE`] when the start must not be
/// trusted.
pub fn take_name(song: &str, start: Option<f64>, sure: bool) -> String {
    let at = start.map_or_else(|| "?".to_string(), |start| start.to_string());
    let name = format!("{song} @{at}");
    if sure && start.is_some() {
        name
    } else {
        format!("{name} {UNSURE}")
    }
}

/// What the rule does now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TakesPhase {
    /// Nothing records; `why` says why not.
    #[default]
    Idle,
    /// A song's takes run (each track says how its own goes).
    Recording,
}

/// One helper track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TakeTrack {
    pub helper: String,
    pub vocal: String,
    /// The slot of its running take.
    #[serde(default)]
    pub slot: Option<u32>,
    /// Whether that slot was last seen recording.
    #[serde(default)]
    pub recording: bool,
    /// What is wrong: why no take can start here, or how the running
    /// song's take ended early.
    #[serde(default)]
    pub problem: Option<String>,
}

/// The takes in `/api/status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct TakesStatus {
    pub instance: String,
    #[serde(default)]
    pub phase: TakesPhase,
    /// The song recorded now.
    #[serde(default)]
    pub song: Option<String>,
    /// Why nothing records while Live plays.
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub tracks: Vec<TakeTrack>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_takes_name_reads_back_as_the_exact_start() {
        let start = 22290.686940843_f64;
        let name = take_name("030 Song @ Home", Some(start), true);
        assert_eq!(name, "030 Song @ Home @22290.686940843");
        let (_, at) = name.rsplit_once('@').unwrap();
        assert_eq!(at.parse::<f64>().unwrap().to_bits(), start.to_bits());
        let third = 1.0_f64 / 3.0;
        let name = take_name("A", Some(third), true);
        assert_eq!(name.trim_start_matches("A @").parse::<f64>(), Ok(third));
    }

    #[test]
    fn a_doubtful_start_says_so() {
        assert_eq!(take_name("A", Some(2.5), false), "A @2.5 unsure");
        assert_eq!(take_name("A", None, false), "A @? unsure");
        assert_eq!(take_name("A", None, true), "A @? unsure");
    }

    #[test]
    fn the_status_is_snake_case_and_an_older_one_reads() {
        let status = TakesStatus {
            instance: "band".into(),
            phase: TakesPhase::Recording,
            song: Some("001 One".into()),
            why: None,
            tracks: vec![TakeTrack::default()],
        };
        let json = serde_json::to_value(&status).unwrap();
        assert_eq!(json["phase"], "recording");
        assert_eq!(serde_json::from_value::<TakesStatus>(json).unwrap(), status);
        let bare: TakesStatus = serde_json::from_str(r#"{"instance":"band"}"#).unwrap();
        assert_eq!(bare.phase, TakesPhase::Idle);
    }
}
