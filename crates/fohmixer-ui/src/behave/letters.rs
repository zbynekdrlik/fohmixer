//! How wide a text is in the letters every page shares (#352: Inter 700,
//! what `wstack-look` brings): one table for whoever has to know it before
//! the browser has drawn it (the names over the faders, the words of the
//! column's keys, the songs of the LUFS history). Nothing is measured on the
//! page; the browser test compares the table with the letters it draws.

/// Inter 700's advances of U+0020 to U+017F (a thousandth of the letters'
/// size, rounded up), as they are up to 14 px; larger ones are drawn a little
/// narrower (the face's optical size), so a width never falls short. A
/// character it does not have is as wide as the widest it has.
const ADVANCES: [u16; 352] = [
    237, 338, 552, 649, 655, 1016, 672, 339, 377, 377, 560, 679, 334, 468, 334, 389, 675, 432, 630,
    646, 677, 623, 650, 582, 651, 650, 334, 343, 679, 679, 679, 560, 1017, 747, 662, 740, 723, 608,
    587, 751, 748, 281, 585, 720, 566, 932, 763, 771, 648, 777, 657, 655, 668, 732, 747, 1038, 739,
    731, 665, 377, 389, 377, 487, 477, 366, 581, 631, 589, 631, 596, 398, 632, 623, 271, 271, 581,
    271, 913, 623, 614, 631, 631, 408, 561, 367, 623, 600, 851, 581, 603, 573, 469, 372, 469, 679,
    1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038,
    1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038, 1038,
    1038, 237, 338, 589, 639, 762, 571, 339, 569, 623, 915, 464, 661, 679, 1038, 663, 439, 460,
    679, 460, 472, 366, 628, 599, 334, 365, 334, 490, 661, 846, 882, 920, 560, 747, 747, 747, 747,
    747, 747, 1023, 740, 608, 608, 608, 608, 281, 281, 281, 281, 760, 763, 771, 771, 771, 771, 771,
    679, 771, 732, 732, 732, 732, 731, 669, 658, 581, 581, 581, 581, 581, 581, 911, 589, 596, 596,
    596, 596, 271, 271, 271, 271, 600, 623, 614, 614, 614, 614, 614, 679, 614, 623, 623, 623, 623,
    603, 631, 603, 747, 581, 747, 581, 747, 581, 740, 589, 740, 589, 740, 589, 740, 589, 723, 755,
    760, 631, 608, 596, 608, 596, 608, 596, 608, 596, 608, 596, 751, 632, 751, 632, 751, 632, 751,
    632, 748, 623, 808, 623, 281, 271, 281, 271, 281, 271, 281, 271, 281, 1038, 865, 543, 585, 271,
    720, 581, 587, 566, 271, 566, 271, 566, 396, 578, 450, 606, 271, 763, 623, 763, 623, 763, 623,
    1038, 763, 623, 771, 614, 771, 614, 771, 614, 1018, 988, 657, 408, 657, 408, 657, 408, 655,
    561, 655, 561, 655, 561, 655, 561, 668, 367, 668, 442, 668, 367, 732, 623, 732, 623, 732, 623,
    732, 623, 732, 623, 732, 623, 1038, 851, 731, 603, 731, 665, 573, 665, 573, 665, 573, 345,
];
/// The ellipsis.
const ELLIPSIS: u16 = 1002;
/// Any other character: the widest letter's (`W`).
const WIDEST: u16 = 1038;

/// One character's width, in the letters' size.
pub fn char_em(c: char) -> f64 {
    let units = match c {
        ' '..='\u{17f}' => ADVANCES[c as usize - ' ' as usize],
        '\u{2026}' => ELLIPSIS,
        _ => WIDEST,
    };
    f64::from(units) / 1000.0
}

/// A text's width, in the letters' size, without any spacing of its letters.
pub fn text_em(text: &str) -> f64 {
    text.chars().map(char_em).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(got: f64, want: f64) {
        assert!((got - want).abs() < 1e-9, "{got} is not {want}");
    }

    #[test]
    fn a_character_has_its_own_width() {
        close(char_em(' '), 0.237);
        close(char_em('0'), 0.675);
        close(char_em('A'), 0.747);
        close(char_em('W'), 1.038);
        close(char_em('~'), 0.679);
        // The letters of our names beyond ASCII, to the table's last one.
        close(char_em('í'), 0.271);
        close(char_em('Š'), 0.655);
        close(char_em('ž'), 0.573);
        close(char_em('\u{17f}'), 0.345);
        close(char_em('…'), 1.002);
    }

    #[test]
    fn a_character_it_does_not_have_is_as_wide_as_the_widest() {
        for c in ['\u{7f}', '\u{1f}', '\u{180}', '→', '⇄'] {
            close(char_em(c), char_em('W'));
        }
        let widest = (' '..='\u{17f}').map(char_em).fold(0.0, f64::max);
        close(widest, char_em('W'));
    }

    #[test]
    fn a_text_is_as_wide_as_its_characters() {
        close(text_em(""), 0.0);
        close(text_em("HAND2"), 3.611);
        close(text_em("VOCALS"), 4.226);
        // Far from one width a character: the count of them says little.
        assert!(text_em("REVERB STREAM") > 6.0 * text_em("ILI"));
        assert!(text_em("MMM") > 3.0 * text_em("III"));
    }
}
