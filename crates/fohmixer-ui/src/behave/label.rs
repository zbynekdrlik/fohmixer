//! The strip label (spec F4): the first word of the track name, after a
//! leading return prefix (`X-`: a letter and a hyphen) is dropped. One
//! function with the hub (#68: the migration labels a marker with what the
//! strip shows), so it lives in the protocol crate.

pub use fohmixer_proto::layout::strip_label;

use super::letters::text_em;

/// The name a strip shows (#68): a marker strip's own label as written,
/// else [`strip_label`] of its track's name.
pub fn shown_label(label: Option<&str>, name: &str) -> String {
    label.map_or_else(|| strip_label(name), str::to_string)
}

/// How a marker strip's problem shows (#68): its `data-mark` and the word
/// on its readout line; none without a problem.
pub fn mark_look(
    mark: Option<fohmixer_proto::layout::StripMark>,
) -> Option<(&'static str, &'static str)> {
    use fohmixer_proto::layout::StripMark;
    match mark? {
        StripMark::Conflict => Some(("conflict", "CONFLICT")),
        StripMark::Problem => Some(("problem", "TAG?")),
    }
}

/// The length the stylesheet sizes a label of the numbers' letters by (`--n`,
/// #21; all of them are as wide): its characters, not its bytes, and at
/// least 1 (an empty label divides by nothing).
pub fn label_chars(label: &str) -> usize {
    label.chars().count().max(1)
}

/// What the stylesheet sizes a name of one line by (`--n` its characters,
/// `--em` its width in the letters' size, #352), as capitals, which is how a
/// strip shows it: at its full size as long as it fits, smaller when it is
/// longer. An empty name counts as one letter (nothing divides by zero).
pub fn line_room(text: &str) -> String {
    written_room(&text.to_uppercase())
}

/// The same for a name that is shown as it is written, not as capitals (a
/// singer's row of the AUTOTUNE panel).
pub fn written_room(text: &str) -> String {
    room(label_chars(text), text_em(text))
}

/// The same for a text that breaks between its words, never in one (a key of
/// the column, #21): the room its longest word needs, as capitals.
pub fn word_room(text: &str) -> String {
    let text = text.to_uppercase();
    let words = || text.split_whitespace();
    let chars = words().map(label_chars).max().unwrap_or(1);
    room(chars, words().map(text_em).fold(0.0, f64::max))
}

fn room(chars: usize, em: f64) -> String {
    let em = if em > 0.0 { em } else { 1.0 };
    format!("--n:{chars};--em:{em:.3};")
}

/// The Live set a strip says it belongs to (#211, the owner's approved
/// `docs/mockups/strip-instance-v1.html`): its instance's name in capitals
/// (`BAND`, `MASTER`, `MBC`; the layout gives an instance no other display
/// name), dim in its info column. None when the instance is empty, or when
/// the strip's side text (`group-side`: its group's name, or an untitled
/// shared group's or a mixed sector layout's set, which the stylesheet
/// shows in capitals) already says that word: every strip says its set
/// once, and never by a pill (the #63 instance tag is gone).
pub fn set_text(instance: &str, side: Option<&str>) -> Option<String> {
    let text = instance.trim().to_uppercase();
    let said = side.is_some_and(|s| s.trim().to_uppercase() == text);
    (!text.is_empty() && !said).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_problem_shows_its_mark_and_word() {
        use fohmixer_proto::layout::StripMark;
        assert_eq!(
            mark_look(Some(StripMark::Conflict)),
            Some(("conflict", "CONFLICT"))
        );
        assert_eq!(
            mark_look(Some(StripMark::Problem)),
            Some(("problem", "TAG?"))
        );
        assert_eq!(mark_look(None), None);
    }

    #[test]
    fn a_marker_strip_shows_its_own_label_whole() {
        assert_eq!(
            shown_label(Some("Vox 1 mastered"), "Vox 1 #"),
            "Vox 1 mastered"
        );
        assert_eq!(shown_label(None, "Vox 1 #"), "Vox");
        assert_eq!(shown_label(None, "A-Reverb #"), "Reverb");
    }

    #[test]
    fn a_label_counts_its_characters_and_at_least_one() {
        assert_eq!(label_chars("TechAlert"), 9);
        assert_eq!(label_chars("Klavír"), 6);
        assert_eq!(label_chars("B"), 1);
        assert_eq!(label_chars(""), 1);
    }

    #[test]
    fn a_name_says_how_long_and_how_wide_it_is_in_capitals() {
        assert_eq!(line_room("HAND2"), "--n:5;--em:3.611;");
        assert_eq!(line_room("Hand2"), line_room("HAND2"));
        assert_eq!(line_room("REVERB PA"), "--n:9;--em:5.571;");
        assert_eq!(line_room("Klavír"), line_room("KLAVÍR"));
        // Nothing to show divides by a letter, not by nothing.
        assert_eq!(line_room(""), "--n:1;--em:1.000;");
    }

    #[test]
    fn a_name_shown_as_it_is_written_needs_the_room_of_its_own_letters() {
        assert_eq!(written_room("BACKING"), line_room("BACKING"));
        assert_eq!(written_room("Backing vox"), "--n:11;--em:5.971;");
        assert_eq!(written_room(""), "--n:1;--em:1.000;");
    }

    #[test]
    fn a_keys_text_says_what_its_longest_word_needs() {
        assert_eq!(word_room("TechAlert"), "--n:9;--em:6.010;");
        assert_eq!(word_room("TechAlert"), line_room("TECHALERT"));
        assert_eq!(word_room("REFRESH ALL"), line_room("REFRESH"));
        assert_eq!(word_room("SOLO Podklady"), line_room("PODKLADY"));
        // The most letters and the most width, though of two words.
        assert_eq!(word_room("ILLILL MWMW"), "--n:6;--em:3.940;");
        assert_eq!(word_room("  "), "--n:1;--em:1.000;");
        assert_eq!(word_room(""), "--n:1;--em:1.000;");
    }

    #[test]
    fn a_strip_says_its_live_set_once() {
        assert_eq!(set_text("band", None).as_deref(), Some("BAND"));
        assert_eq!(set_text("master", None).as_deref(), Some("MASTER"));
        assert_eq!(set_text("mbc", None).as_deref(), Some("MBC"));
        // A group's title leaves the set to the mark, another set's word too.
        assert_eq!(set_text("band", Some("Stage")).as_deref(), Some("BAND"));
        assert_eq!(set_text("mbc", Some("MASTER")).as_deref(), Some("MBC"));
        // The side already says it (shown in capitals): no second word.
        assert_eq!(set_text("band", Some("BAND")), None);
        assert_eq!(set_text("master", Some("Master")), None);
        assert_eq!(set_text("master", Some(" master ")), None);
        assert_eq!(set_text(" mbc ", Some("MBC")), None);
        // No instance, no mark.
        assert_eq!(set_text("", None), None);
        assert_eq!(set_text("  ", Some("")), None);
    }
}
