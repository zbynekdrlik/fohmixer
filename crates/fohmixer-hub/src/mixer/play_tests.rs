use std::time::Instant;

use fohmixer_desk::{Mixer, Played, plays, strip};
use wstack_mixer::Strip;
use wstack_mixer::follow::Live;

use super::*;
use crate::review::hall_file::tests::write_wav;

const KEY: &str = "a-key-of-the-tests-mixer-0123456789";
const REVIEW: &str = "strip:review";
const SECS_5: Duration = Duration::from_secs(5);

/// A mixer, and the deck of its strip.
struct Rig {
    mixer: Option<Mixer>,
    surface: Surface,
    _live: mpsc::Receiver<Live>,
    deck: Deck,
    dir: tempfile::TempDir,
}

impl Drop for Rig {
    fn drop(&mut self) {
        self.gone();
    }
}

impl Rig {
    async fn with(strips: Vec<Strip>) -> Self {
        let mixer = Mixer::start("127.0.0.1:0", KEY, strips, &[]);
        let address = format!("http://{}", mixer.address);
        let (surface, _live) = Surface::open(&address, KEY, WHO).unwrap();
        let mut seen = surface.seen();
        let there = seen.wait_for(|seen| why_away(seen).is_none());
        tokio::time::timeout(SECS_5, there).await.unwrap().unwrap();
        let (deck, plays) = deck(REVIEW);
        tokio::spawn(plays.attend(surface.clone()));
        Self {
            mixer: Some(mixer),
            surface,
            _live,
            deck,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    async fn at(rate: u32) -> Self {
        Self::with(vec![
            strip("strip:vox", "Vox"),
            plays(strip(REVIEW, "Review"), rate),
        ])
        .await
    }

    /// A file of `ms`, no two of its samples near each other the same.
    async fn loaded(&self, ms: usize) -> Vec<f32> {
        let sample = |n: usize| (n % 1_000) as f32 / 2_000.0;
        let samples: Vec<f32> = (0..ms * 48 * CHANNELS).map(sample).collect();
        let path = self.dir.path().join("hall-1.wav");
        write_wav(&path, &samples);
        self.deck.load(path).await.unwrap();
        samples
    }

    /// The mixer's program ends.
    fn gone(&mut self) {
        if let Some(mixer) = self.mixer.take() {
            mixer.stop();
        }
    }

    fn played(&self) -> Vec<Played> {
        self.mixer.as_ref().unwrap().played()
    }

    /// What was played last, as soon as it is as `so`.
    async fn last(&self, so: impl Fn(&Played) -> bool) -> Played {
        let until = Instant::now() + SECS_5;
        loop {
            if let Some(last) = self.played().pop()
                && so(&last)
            {
                return last;
            }
            assert!(Instant::now() < until, "never so");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

fn whose<T>(came: Came<T>) -> HallWhy {
    came.err().expect("not done").0
}

#[tokio::test]
async fn the_file_is_played_from_its_place_to_its_end() {
    let rig = Rig::at(48_000).await;
    let samples = rig.loaded(400).await;
    assert!(!rig.deck.look().await.unwrap().plays, "only loaded");
    rig.deck.fire(150).await.unwrap();
    let look = rig.deck.look().await.unwrap();
    assert!(look.plays && (150..400).contains(&look.at_ms), "{look:?}");

    let played = rig.last(|played| played.end.is_some()).await;
    assert_eq!((&*played.strip, &*played.by), (REVIEW, "fohmixer"));
    assert_eq!(played.first, Some(150 * 48));
    assert!(played.heard == samples[150 * 48 * CHANNELS..], "the sound");
    assert_eq!(played.end, Some(PlayEnd::Finished));
    let until = Instant::now() + SECS_5;
    while rig.deck.look().await.unwrap().plays {
        assert!(Instant::now() < until, "it says that it plays");
    }
    assert_eq!(rig.played().len(), 1);
}

#[tokio::test]
async fn a_mixer_at_twice_the_rate_gets_it_doubled() {
    let rig = Rig::at(96_000).await;
    let samples = rig.loaded(300).await;
    rig.deck.fire(100).await.unwrap();
    let played = rig.last(|played| played.end.is_some()).await;
    assert_eq!(played.first, Some(100 * 96));
    let wanted = Doubler::new().push(&samples[100 * 48 * CHANNELS..]);
    assert!(played.heard == wanted, "the sound");
    // The mixer says ten times a second what is heard.
    let look = rig.deck.look().await.unwrap();
    assert!((150..=300).contains(&look.at_ms), "{look:?}");
}

#[tokio::test]
async fn a_pause_and_another_start_end_what_plays() {
    let rig = Rig::at(96_000).await;
    rig.loaded(60_000).await;
    rig.deck.pause().await.unwrap();
    rig.deck.fire(0).await.unwrap();
    rig.last(|played| !played.heard.is_empty()).await;
    rig.deck.pause().await.unwrap();
    assert!(!rig.deck.look().await.unwrap().plays);
    rig.last(|played| played.end == Some(PlayEnd::Stopped))
        .await;

    for at_ms in [10_000, 20_000] {
        rig.deck.fire(at_ms).await.unwrap();
        let first = Some(at_ms * 96);
        rig.last(|played| played.first == first).await;
    }
    let ends: Vec<_> = rig.played().into_iter().map(|played| played.end).collect();
    let stopped = Some(PlayEnd::Stopped);
    assert_eq!(ends, [stopped.clone(), stopped, None]);
}

#[tokio::test]
async fn a_sweep_ends_all_of_it_and_says_what_there_was() {
    let rig = Rig::at(96_000).await;
    let found = |clip| {
        let found = Found {
            clip: Some(clip),
            ran: false,
        };
        Ok((found, None))
    };
    assert_eq!(rig.deck.sweep().await, found(false));
    rig.loaded(60_000).await;
    rig.deck.fire(0).await.unwrap();
    assert_eq!(rig.deck.sweep().await, found(true));
    rig.last(|played| played.end == Some(PlayEnd::Stopped))
        .await;
    assert_eq!(whose(rig.deck.fire(0).await), HallWhy::File, "no file");
    assert_eq!(rig.deck.sweep().await, found(false));
    let none = rig.dir.path().join("none.wav");
    assert_eq!(whose(rig.deck.load(none).await), HallWhy::File);
}

#[tokio::test]
async fn a_strip_that_cannot_play_it_is_said_before_and_refused() {
    let mono = |mut strip: Strip| {
        strip.can.play.as_mut().unwrap().channels = 1;
        strip
    };
    let review = || strip(REVIEW, "Review");
    for (strips, says) in [
        (vec![strip("strip:vox", "Vox")], "is not there"),
        (vec![review()], "is none to play into"),
        (vec![plays(review(), 44_100)], "takes sound of another kind"),
        (
            vec![mono(plays(review(), 48_000))],
            "takes sound of another kind",
        ),
    ] {
        let rig = Rig::with(strips).await;
        let (found, why) = rig.deck.sweep().await.unwrap();
        assert_eq!((found.clip, found.ran), (None, false));
        assert!(why.unwrap().ends_with(says), "{says}");
        let path = rig.dir.path().join("hall-1.wav");
        write_wav(&path, &[]);
        assert_eq!(whose(rig.deck.load(path).await), HallWhy::Refused);
        assert_eq!(whose(rig.deck.fire(0).await), HallWhy::Refused);
    }
}

#[tokio::test]
async fn a_strip_that_somebody_else_plays_into_is_refused() {
    let rig = Rig::at(96_000).await;
    rig.loaded(1_000).await;
    let other = Play {
        set_up: rig
            .surface
            .seen()
            .borrow()
            .state
            .as_ref()
            .unwrap()
            .mixer
            .set_up
            .version,
        strip: REVIEW.into(),
        by: "another".into(),
        rate: 96_000,
        channels: 2,
    };
    let _other = rig.surface.play(other, 0).await.unwrap();
    assert_eq!(whose(rig.deck.fire(0).await), HallWhy::Refused);
    assert!(!rig.deck.look().await.unwrap().plays);
}

#[tokio::test]
async fn with_the_mixer_gone_nothing_plays() {
    let mut rig = Rig::at(96_000).await;
    rig.loaded(60_000).await;
    rig.deck.fire(0).await.unwrap();
    rig.last(|played| !played.heard.is_empty()).await;
    rig.gone();
    let mut seen = rig.surface.seen();
    let away = seen.wait_for(|seen| why_away(seen).is_some());
    tokio::time::timeout(SECS_5, away).await.unwrap().unwrap();
    assert!(!rig.deck.look().await.unwrap().plays);
    assert_eq!(whose(rig.deck.sweep().await), HallWhy::Master);
    assert_eq!(whose(rig.deck.fire(0).await), HallWhy::Master);
}

#[tokio::test]
async fn a_mixer_that_is_not_ready_any_more_is_quiet() {
    let rig = Rig::at(96_000).await;
    rig.loaded(60_000).await;
    rig.deck.fire(0).await.unwrap();
    rig.last(|played| !played.heard.is_empty()).await;
    let desk = &rig.mixer.as_ref().unwrap().desk;
    desk.now(REVIEW, |now| {
        now.mute = Some(wstack_mixer::Value::is(false))
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.deck.look().await.unwrap().plays, "another news of it");
    desk.ready(Err("the card is gone".into()));
    rig.last(|played| played.end == Some(PlayEnd::Stopped))
        .await;
    assert!(!rig.deck.look().await.unwrap().plays);
}

#[tokio::test]
async fn a_strip_that_is_not_quiet_yet_is_waited_for() {
    let rig = Rig::at(96_000).await;
    rig.loaded(1_000).await;
    let by_another = || async {
        let list = rig.surface.seen().borrow().state.clone().unwrap();
        let play = Play {
            set_up: list.mixer.set_up.version,
            strip: REVIEW.into(),
            by: "another".into(),
            rate: 96_000,
            channels: 2,
        };
        rig.surface.play(play, 0).await.unwrap()
    };
    let other = by_another().await;
    let fired = rig.deck.fire(0);
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(other);
    fired.await.unwrap();
    rig.last(|played| played.by == WHO && !played.heard.is_empty())
        .await;
    rig.deck.pause().await.unwrap();

    // Not for ever.
    let _other = by_another().await;
    let began = Instant::now();
    let (whose, why) = rig.deck.fire(0).await.unwrap_err();
    assert_eq!(whose, HallWhy::Refused);
    assert!(why.contains("another"), "{why}");
    assert!(began.elapsed() < 2 * PATIENCE);
}

#[tokio::test]
async fn a_strip_that_refuses_for_another_reason_is_not_waited_for() {
    let rig = Rig::at(96_000).await;
    let player = Player {
        surface: rig.surface.clone(),
        strip: REVIEW.into(),
        file: None,
        on: None,
    };
    // The list changed between the look at it and the play.
    let mut play = player.play().unwrap();
    play.set_up -= 1;
    let began = Instant::now();
    let Err(NotDone::Refused(why)) = player.begun(play, 0).await else {
        panic!("another list was taken");
    };
    assert_eq!(why.code, Reason::OldSetUp);
    assert!(began.elapsed() < PATIENCE / 2);
}

#[tokio::test]
async fn a_hub_that_ends_leaves_nothing_playing() {
    let mut rig = Rig::at(96_000).await;
    rig.loaded(60_000).await;
    rig.deck.fire(0).await.unwrap();
    rig.last(|played| !played.heard.is_empty()).await;
    let (own, plays) = deck(REVIEW);
    rig.deck = own;
    rig.last(|played| played.end == Some(PlayEnd::Stopped))
        .await;
    // Nobody follows the mixer: it has no key.
    drop(plays);
    assert_eq!(whose(rig.deck.sweep().await), HallWhy::Master);
}
