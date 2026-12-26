//! What the page asks the hub for and what it makes of the answers: only the
//! newest question's answer counts, whatever was picked meanwhile and however
//! often, and a song picked while another plays goes on playing.

/// The page's questions.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Asks {
    newest: u64,
    play: bool,
}

impl Asks {
    /// A day is opened, its first song in silence: the question's number.
    pub fn day(&mut self) -> u64 {
        self.play = false;
        self.next()
    }

    /// A song is picked, while one `plays` or not: the question's number.
    pub fn song(&mut self, plays: bool) -> u64 {
        self.play |= plays;
        self.next()
    }

    fn next(&mut self) -> u64 {
        self.newest += 1;
        self.newest
    }

    /// Whether the answer to question `nth` is still wanted.
    pub fn wants(&self, nth: u64) -> bool {
        self.newest == nth
    }

    /// The song asked for is here: whether it plays.
    pub fn opened(&mut self) -> bool {
        std::mem::take(&mut self.play)
    }
}

/// What a read of the hub came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer<T> {
    Here(T),
    /// The login is over.
    Out,
    /// The hub does not answer, or cannot now: it is asked again.
    Later,
    /// What was asked for is no more, or nothing this page can read: asking
    /// again changes nothing.
    Never,
}

impl<T> Answer<T> {
    /// `got`: the hub's status and body, or why there is none.
    pub fn of(got: Result<(u16, String), String>, read: impl FnOnce(&str) -> Option<T>) -> Self {
        match got {
            Ok((200, body)) => read(&body).map_or(Self::Never, Self::Here),
            Ok((401 | 403, _)) => Self::Out,
            Ok((404, _)) => Self::Never,
            Ok(_) | Err(_) => Self::Later,
        }
    }

    /// What the page says of it above the songs; `what` was asked for.
    pub fn note(&self, what: What) -> Option<&'static str> {
        match (self, what) {
            (Self::Here(_) | Self::Out, _) => None,
            (Self::Later, _) => Some("The hub does not answer, asking again"),
            (Self::Never, What::List) => Some("This page cannot read the hub's list, reload it"),
            (Self::Never, What::Song) => Some("This recording cannot be opened"),
        }
    }
}

/// What was asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// The days, or a day's songs.
    List,
    Song,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_newest_questions_answer_counts() {
        let mut asks = Asks::default();
        // A day, another one, and the first again before it answered.
        let first = asks.day();
        let other = asks.day();
        let again = asks.day();
        assert_eq!(
            [first, other, again].map(|nth| asks.wants(nth)),
            [false, false, true]
        );
        let song = asks.song(false);
        assert_eq!([again, song].map(|nth| asks.wants(nth)), [false, true]);
    }

    #[test]
    fn a_song_picked_while_one_plays_goes_on_playing() {
        let mut asks = Asks::default();
        asks.song(false);
        assert!(!asks.opened());
        // The first pick stops the player, the second finds it silent.
        asks.song(true);
        asks.song(false);
        assert!(asks.opened());
        assert!(!asks.opened(), "once");
        asks.song(true);
        asks.day();
        asks.song(false);
        assert!(!asks.opened(), "a day opens in silence");
    }

    #[test]
    fn an_answer_is_told_apart_from_none() {
        let read = |got: Result<(u16, &str), &str>| {
            let got = got
                .map(|(status, body)| (status, body.to_string()))
                .map_err(str::to_string);
            Answer::of(got, |body| body.parse::<u8>().ok())
        };
        assert_eq!(read(Ok((200, "7"))), Answer::Here(7));
        assert_eq!(read(Ok((200, "seven"))), Answer::Never);
        assert_eq!(read(Ok((404, "7"))), Answer::Never);
        for over in [401, 403] {
            assert_eq!(read(Ok((over, "7"))), Answer::Out);
        }
        for later in [Ok((500, "7")), Ok((502, "")), Err("no network")] {
            assert_eq!(read(later), Answer::Later);
        }
    }

    #[test]
    fn what_does_not_come_is_said() {
        let note = |answer: Answer<()>| [What::List, What::Song].map(|what| answer.note(what));
        assert_eq!(note(Answer::Here(())), [None, None]);
        assert_eq!(note(Answer::Out), [None, None]);
        let asking = Some("The hub does not answer, asking again");
        assert_eq!(note(Answer::Later), [asking, asking]);
        let never = [
            Some("This page cannot read the hub's list, reload it"),
            Some("This recording cannot be opened"),
        ];
        assert_eq!(note(Answer::Never), never);
    }
}
