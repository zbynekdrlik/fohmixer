//! What the tray shows (decided here, carried out by the Windows glue): the
//! picture, the text over the icon and the menu from the hub's state and its
//! links, and when a new state is worth a log line.

use fohmixer_proto::VersionInfo;

use crate::links::Links;

/// The hub's state as the tray sees it: `GET /api/version` on the hub's local
/// address, the one endpoint it answers without a login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubState {
    /// The tray just started.
    Unknown,
    /// The hub answered with its version.
    Up(VersionInfo),
    /// It did not, or something else answered: the whole error, for the log.
    Down(String),
}

/// What a line of the menu, or a click on the icon, does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Do {
    /// The hub's page: its local URL in the browser.
    Open,
    /// This public URL to the clipboard.
    Copy(String),
    /// Ends the tray only; the hub keeps running.
    End,
}

/// A line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    Text(String),
    Gap,
    Does(String, Do),
}

/// The menu: the hub's version, Open, Copy URL while there is a public one
/// (remote access set up), Quit.
pub fn menu(state: &HubState, links: &Links) -> Vec<Item> {
    let does = |text: &str, what| Item::Does(text.to_string(), what);
    let mut menu = vec![
        Item::Text(version_line(state)),
        Item::Gap,
        does("Open fohmixer", Do::Open),
    ];
    if let Some(url) = &links.public {
        menu.push(does(&format!("Copy URL ({url})"), Do::Copy(url.clone())));
    }
    menu.extend([Item::Gap, does("Quit tray (hub keeps running)", Do::End)]);
    menu
}

/// The picture's side in pixels, as Windows shows it at 200 %; it makes a
/// smaller one of it elsewhere.
pub const SIDE: u32 = 32;

const BACKGROUND: [u8; 3] = [0x1F, 0x25, 0x33];
const TRACK: [u8; 3] = [0x8A, 0x93, 0xA6];
const CAP: [u8; 3] = [0xFF, 0xA0, 0x28];

/// The middle of each fader's cap.
const CAPS: [(u32, u32); 3] = [(8, 19), (16, 12), (24, 16)];

/// The colour of a pixel of the picture, `None` where it is clear: three
/// faders on a dark square with round corners, as `scripts/tray_icon.py`
/// draws the exe's icon.
pub fn pixel(x: u32, y: u32) -> Option<[u8; 3]> {
    let near = |at: u32, middle: u32, half: u32| (middle - half..middle + half).contains(&at);
    if CAPS
        .iter()
        .any(|&(cx, cy)| near(x, cx, 4) && near(y, cy, 2))
    {
        Some(CAP)
    } else if CAPS.iter().any(|&(cx, _)| near(x, cx, 1)) && (6..26).contains(&y) {
        Some(TRACK)
    } else {
        is_in_square(x, y).then_some(BACKGROUND)
    }
}

/// Whether the middle of a pixel is inside the square, whose corners have a
/// fifth of its side as radius. In tenths of a pixel.
fn is_in_square(x: u32, y: u32) -> bool {
    let (side, radius) = (SIDE * 10, SIDE * 2);
    let past = |at: u32| {
        let at = at * 10 + 5;
        at.abs_diff(at.clamp(radius, side - radius))
    };
    past(x).pow(2) + past(y).pow(2) <= radius.pow(2)
}

/// The text over the icon for the hub's state; `tray_version` is this tray's
/// version, named when the hub runs another one (a tray left from before an
/// update).
pub fn over(state: &HubState, tray_version: &str) -> String {
    match state {
        HubState::Unknown => "fohmixer: checking the hub".to_string(),
        HubState::Up(info) => {
            let other = if info.version == tray_version {
                String::new()
            } else {
                format!(" (this tray is v{tray_version})")
            };
            format!(
                "fohmixer v{} ({}): hub running{other}",
                info.version, info.git_hash
            )
        }
        HubState::Down(_) => "fohmixer: hub not answering".to_string(),
    }
}

/// The menu's first line.
pub fn version_line(state: &HubState) -> String {
    match state {
        HubState::Unknown => "Hub: checking".to_string(),
        HubState::Up(info) => format!("Hub v{} ({})", info.version, info.git_hash),
        HubState::Down(_) => "Hub: not answering".to_string(),
    }
}

/// What the log has of the hub: the version that answers, or the reasons of
/// this outage. So a state is told once and not at each look, also when a
/// closed port is refused at one look and out of time at the next.
#[derive(Debug, Default)]
pub struct Told(Vec<HubState>);

impl Told {
    /// Whether the log has to say `state`, as told from now on: the hub went
    /// up or down, it is another build, or it is down for another reason.
    pub fn is_news(&mut self, state: &HubState) -> bool {
        if self.0.contains(state) {
            return false;
        }
        let is_down = |state: &HubState| matches!(state, HubState::Down(_));
        self.0.retain(|told| is_down(told) && is_down(state));
        self.0.push(state.clone());
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up(version: &str, hash: &str) -> HubState {
        HubState::Up(VersionInfo {
            version: version.to_string(),
            git_hash: hash.to_string(),
            branch: "master".to_string(),
            build_time: "1790000000".to_string(),
        })
    }

    fn down(why: &str) -> HubState {
        HubState::Down(why.to_string())
    }

    /// The picture is one the exe has too: both are drawn by one rule.
    #[test]
    fn the_picture_is_the_32_px_one_of_the_exes_icon() {
        let icon = include_bytes!("../icons/icon.ico");
        let word = |at: usize| u32::from_le_bytes(icon[at..at + 4].try_into().unwrap()) as usize;
        // Its list has 16 bytes a picture: the side first, where it is last.
        let entry = (0..usize::from(icon[4]))
            .map(|i| 6 + 16 * i)
            .find(|&entry| icon[entry] == 32)
            .unwrap();
        // After a head of 40 bytes: blue, green, red and alpha, from the bottom up.
        let pixels = word(entry + 12) + 40;
        for (x, y) in (0..SIDE).flat_map(|y| (0..SIDE).map(move |x| (x, y))) {
            let at = pixels + 4 * ((SIDE - 1 - y) * SIDE + x) as usize;
            let [blue, green, red, alpha] = icon[at..at + 4].try_into().unwrap();
            let drawn = (alpha != 0).then_some([red, green, blue]);
            assert_eq!(pixel(x, y), drawn, "{x}, {y}");
        }
    }

    fn links() -> Links {
        Links::new(8480, None)
    }

    #[test]
    fn the_menu_has_the_version_open_and_quit() {
        let state = up("2.4.0", "abc1234");
        assert_eq!(
            menu(&state, &links()),
            [
                Item::Text("Hub v2.4.0 (abc1234)".into()),
                Item::Gap,
                Item::Does("Open fohmixer".into(), Do::Open),
                Item::Gap,
                Item::Does("Quit tray (hub keeps running)".into(), Do::End),
            ]
        );
    }

    #[test]
    fn copy_url_comes_and_goes_with_the_public_url() {
        let public = Links::new(8480, Some(("foh.example.org", 443)));
        let menu = |links| menu(&HubState::Unknown, links);
        let url = "https://foh.example.org/";
        let mut without = menu(&public);
        let copy = without.remove(3);
        let text = format!("Copy URL ({url})");
        assert_eq!(copy, Item::Does(text, Do::Copy(url.into())));
        assert_eq!(without, menu(&links()));
    }

    #[test]
    fn the_text_over_the_icon_names_the_version_of_a_running_hub() {
        assert_eq!(
            over(&up("0.1.0-dev.25", "abc1234"), "0.1.0-dev.25"),
            "fohmixer v0.1.0-dev.25 (abc1234): hub running"
        );
    }

    #[test]
    fn the_text_over_the_icon_names_a_tray_of_another_version() {
        assert_eq!(
            over(&up("0.1.0-dev.26", "def5678"), "0.1.0-dev.25"),
            "fohmixer v0.1.0-dev.26 (def5678): hub running (this tray is v0.1.0-dev.25)"
        );
    }

    #[test]
    fn the_text_over_the_icon_without_an_answer() {
        assert_eq!(
            over(&down("http status: 503"), "0.1.0"),
            "fohmixer: hub not answering"
        );
        assert_eq!(
            over(&HubState::Unknown, "0.1.0"),
            "fohmixer: checking the hub"
        );
    }

    #[test]
    fn the_version_line_follows_the_hub() {
        assert_eq!(version_line(&HubState::Unknown), "Hub: checking");
        assert_eq!(
            version_line(&up("0.1.0-dev.25", "abc1234")),
            "Hub v0.1.0-dev.25 (abc1234)"
        );
        assert_eq!(version_line(&down("x")), "Hub: not answering");
    }

    /// What the log says of these states, one after the other.
    fn log_of<const N: usize>(states: [HubState; N]) -> [bool; N] {
        let mut told = Told::default();
        states.map(|state| told.is_news(&state))
    }

    #[test]
    fn the_log_says_when_the_hub_goes_up_or_down() {
        let (hub, gone) = (up("1.0.0", "a"), down("refused"));
        assert_eq!(log_of([gone.clone(), hub.clone()]), [true, true]);
        // A second outage for the same reason too.
        assert_eq!(log_of([gone.clone(), hub, gone]), [true, true, true]);
    }

    #[test]
    fn a_state_that_stays_is_told_once() {
        let (hub, gone) = (up("1.0.0", "a"), down("refused"));
        assert_eq!(log_of([hub.clone(), hub]), [true, false]);
        assert_eq!(log_of([gone.clone(), gone]), [true, false]);
    }

    #[test]
    fn another_build_is_told() {
        let builds = [up("1.0.0", "a"), up("1.0.1", "a"), up("1.0.1", "b")];
        assert_eq!(log_of(builds), [true, true, true]);
        // The one before again: a rollback.
        let back = [up("1.0.0", "a"), up("1.0.1", "a"), up("1.0.0", "a")];
        assert_eq!(log_of(back), [true, true, true]);
    }

    /// The text over the icon has no reason, so the log has each of them.
    #[test]
    fn each_reason_of_an_outage_is_told_once() {
        let (refused, late) = (down("refused"), down("timeout"));
        let states = [refused.clone(), late.clone(), refused, late, down("503")];
        assert_eq!(log_of(states), [true, true, false, false, true]);
    }
}
