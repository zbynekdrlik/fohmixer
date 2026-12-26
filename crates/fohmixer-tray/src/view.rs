//! What the tray shows (decided here, carried out by the Windows glue): the
//! picture, the text over the icon and the menu from the hub's state and its
//! links, when a new state is worth a log line, and how Open finds or starts
//! the app window (#280).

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
    /// The hub's page: the app window, or its local URL in the browser.
    Open,
    /// The tag manual (#68): the hub's `/znacky.html` in the browser.
    Manual,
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

/// The menu: the hub's version, Open, the tag manual, Copy URL while there is
/// a public one (remote access set up), Quit.
pub fn menu(state: &HubState, links: &Links) -> Vec<Item> {
    let does = |text: &str, what| Item::Does(text.to_string(), what);
    let mut menu = vec![
        Item::Text(version_line(state)),
        Item::Gap,
        does(open_label(links.mbc_only), Do::Open),
        does("Tag manual", Do::Manual),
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

/// The menu's Open item on a hub that serves the MBC Live alone (#280).
pub const OPEN_MBC: &str = "Open MBC mixer";
/// The menu's Open item elsewhere.
pub const OPEN_FOHMIXER: &str = "Open fohmixer";

/// The Open item's label: it names what it opens (#280).
pub fn open_label(mbc_only: bool) -> &'static str {
    if mbc_only { OPEN_MBC } else { OPEN_FOHMIXER }
}

/// The page's title (`crates/fohmixer-ui/index.html`), the title of its app
/// window: a browser's tab window adds its own name to it.
pub const APP_TITLE: &str = "fohmixer";

/// How long after the tray started the app window it starts no second one
/// while none shows yet (#280): a browser's first window takes seconds.
pub const START_GAP_MS: u64 = 15_000;

/// The file name of a Windows (or any) path: what follows its last `\` or
/// `/`.
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// The page an app command opens: the value of its `--app=` word (a
/// Chromium app window), `None` without one.
pub fn app_page(app: &[String]) -> Option<&str> {
    app.iter()
        .find_map(|word| word.strip_prefix("--app="))
        .filter(|page| !page.is_empty())
}

/// Whether `title` is what an app window of `page` shows while it has no
/// page title (#280, the review round): the page still loading shows its
/// address (`localhost:8480/`, with or without its scheme), the browser's
/// error page while the hub does not answer its host (`localhost`). A tab
/// window adds ` - <browser>` to any title, so a title with ` - ` is none.
/// Accepted: a window of the same program titled just the host on another
/// page of it (none on the MBC PC: Brave runs only the app window there).
pub fn titled_by_page(title: &str, page: &str) -> bool {
    let address = page.split_once("://").map_or(page, |(_, rest)| rest);
    let host = address.split([':', '/']).next().unwrap_or(address);
    let bare = address.trim_end_matches('/');
    !host.is_empty()
        && !title.contains(" - ")
        && (title == host
            || shows_address(title, bare)
            || shows_address(title, page.trim_end_matches('/')))
}

/// Whether `title` is `address`, alone or followed by its path, query or
/// fragment (never another port that begins with it: `localhost:80` is not
/// `localhost:8080`).
fn shows_address(title: &str, address: &str) -> bool {
    title
        .strip_prefix(address)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']))
}

/// Whether a visible top-level window is the app window (#280): its title is
/// the page's (or, with `page`, the one an app window of that page shows
/// before or without it, [`titled_by_page`]), and its process's image has
/// the file name of the app's program (case aside, as Windows names files).
pub fn is_app_window(title: &str, image: &str, program: &str, page: Option<&str>) -> bool {
    let name = file_name(image);
    let titled = title == APP_TITLE || page.is_some_and(|page| titled_by_page(title, page));
    titled && !name.is_empty() && name.eq_ignore_ascii_case(file_name(program))
}

/// What Open does with an app command (#280).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStep {
    /// Bring the open app window to the front (restored when minimized).
    Focus,
    /// Start the app command.
    Start,
    /// Nothing: the tray started it less than [`START_GAP_MS`] ago and its
    /// window does not show yet.
    Wait,
}

/// Open's step: the app window when one is open, else a start, unless the
/// tray started one less than [`START_GAP_MS`] ago.
pub fn open_step(found: bool, since_start_ms: Option<u64>) -> OpenStep {
    if found {
        OpenStep::Focus
    } else if since_start_ms.is_some_and(|ms| ms < START_GAP_MS) {
        OpenStep::Wait
    } else {
        OpenStep::Start
    }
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
    fn the_menu_has_the_version_open_the_manual_and_quit() {
        let state = up("2.4.0", "abc1234");
        assert_eq!(
            menu(&state, &links()),
            [
                Item::Text("Hub v2.4.0 (abc1234)".into()),
                Item::Gap,
                Item::Does("Open fohmixer".into(), Do::Open),
                Item::Does("Tag manual".into(), Do::Manual),
                Item::Gap,
                Item::Does("Quit tray (hub keeps running)".into(), Do::End),
            ]
        );
        let mbc = Links::parse("[[instances]]\nname = \"mbc\"\nport = 39103\n").unwrap();
        let open = Item::Does("Open MBC mixer".into(), Do::Open);
        assert_eq!(menu(&state, &mbc)[2], open);
    }

    #[test]
    fn copy_url_comes_and_goes_with_the_public_url() {
        let public = Links::new(8480, Some(("foh.example.org", 443)));
        let menu = |links| menu(&HubState::Unknown, links);
        let url = "https://foh.example.org/";
        let mut without = menu(&public);
        let copy = without.remove(4);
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

    #[test]
    fn the_open_item_names_the_mbc_mixer_on_the_mbc_hub() {
        assert_eq!(open_label(true), "Open MBC mixer");
        assert_eq!(open_label(false), "Open fohmixer");
    }

    #[test]
    fn the_app_title_is_the_pages_title() {
        let page = include_str!("../../fohmixer-ui/index.html");
        assert!(
            page.contains(&format!("<title>{APP_TITLE}</title>")),
            "index.html's title is no longer {APP_TITLE:?}"
        );
    }

    #[test]
    fn file_name_takes_what_follows_the_last_separator() {
        assert_eq!(file_name(r"C:\Program Files\Brave\brave.exe"), "brave.exe");
        assert_eq!(file_name("/usr/bin/brave"), "brave");
        assert_eq!(file_name(r"C:\a/b\c.exe"), "c.exe");
        assert_eq!(file_name(r"C:\a\b/c.exe"), "c.exe");
        assert_eq!(file_name("brave.exe"), "brave.exe");
        assert_eq!(file_name(r"C:\dir\"), "");
        assert_eq!(file_name(""), "");
    }

    #[test]
    fn the_app_window_is_the_pages_title_in_the_apps_program() {
        let brave = r"C:\Program Files\BraveSoftware\Brave-Browser\Application\brave.exe";
        assert!(is_app_window("fohmixer", brave, brave, PAGE));
        // Windows names files without case; the program may be named bare.
        assert!(is_app_window(
            "fohmixer",
            r"C:\PROGRAM FILES\BRAVE\BRAVE.EXE",
            "brave.exe",
            PAGE
        ));
    }

    #[test]
    fn a_tab_another_page_or_another_program_is_no_app_window() {
        let brave = r"C:\Brave\brave.exe";
        // A tab window adds the browser's name.
        assert!(!is_app_window("fohmixer - Brave", brave, brave, PAGE));
        assert!(!is_app_window("Fohmixer tags", brave, brave, PAGE));
        assert!(!is_app_window("", brave, brave, PAGE));
        assert!(!is_app_window("Fohmixer", brave, brave, PAGE));
        assert!(!is_app_window(
            "fohmixer",
            r"C:\Edge\msedge.exe",
            brave,
            PAGE
        ));
        // An image that could not be read names no program.
        assert!(!is_app_window("fohmixer", "", brave, PAGE));
        assert!(!is_app_window("fohmixer", r"C:\dir\", r"C:\other\", PAGE));
    }

    /// The page the MBC install's app command opens.
    const PAGE: Option<&str> = Some("http://localhost:8480/");

    fn words(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_app_page_is_the_app_words_value() {
        let app = words(&[
            r"C:\Brave\brave.exe",
            "--profile-directory=Profile 1",
            "--app=http://localhost:8480/",
            "--start-maximized",
        ]);
        assert_eq!(app_page(&app), Some("http://localhost:8480/"));
        assert_eq!(app_page(&words(&["brave.exe", "--new-window"])), None);
        assert_eq!(app_page(&words(&["brave.exe", "--app="])), None);
        assert_eq!(app_page(&[]), None);
    }

    #[test]
    fn an_app_window_without_its_page_title_is_still_the_app_window() {
        // The review round: the hub down (the error page names the host) or
        // the page loading (its address) must not start a second window.
        let brave = r"C:\Brave\brave.exe";
        for title in [
            "localhost",
            "localhost:8480/",
            "localhost:8480",
            "localhost:8480/#main",
            "http://localhost:8480/",
        ] {
            assert!(is_app_window(title, brave, brave, PAGE), "{title}");
        }
        // Without a page only the page's own title counts.
        assert!(!is_app_window("localhost", brave, brave, None));
        assert!(is_app_window("fohmixer", brave, brave, None));
    }

    #[test]
    fn a_tab_or_another_address_is_not_titled_by_the_page() {
        let page = "http://localhost:8480/";
        assert!(!titled_by_page("localhost - Brave", page));
        assert!(!titled_by_page("localhost:8480/ - Brave", page));
        assert!(!titled_by_page("example.org", page));
        assert!(!titled_by_page("local", page));
        assert!(!titled_by_page("", page));
        assert!(!titled_by_page("localhost:9000/", page));
        // A page without a host names nothing.
        assert!(!titled_by_page("", "http://"));
        assert!(!titled_by_page("x", "http://"));
        // A page given without a scheme.
        assert!(titled_by_page("localhost", "localhost:8480/"));
        assert!(titled_by_page("localhost:8480/", "localhost:8480"));
    }

    #[test]
    fn another_port_that_begins_with_the_pages_is_not_its_address() {
        let page = "http://localhost:80/";
        assert!(!titled_by_page("localhost:8080/", page));
        assert!(!titled_by_page("http://localhost:8080/", page));
        assert!(titled_by_page("localhost:80", page));
        assert!(titled_by_page("localhost:80/x", page));
        assert!(titled_by_page("localhost:80?a", page));
        assert!(titled_by_page("localhost:80#a", page));
        assert!(titled_by_page("http://localhost:80/", page));
    }

    #[test]
    fn open_focuses_an_open_app_window_else_starts_one() {
        assert_eq!(open_step(true, None), OpenStep::Focus);
        assert_eq!(open_step(true, Some(0)), OpenStep::Focus);
        assert_eq!(open_step(false, None), OpenStep::Start);
    }

    #[test]
    fn a_start_waits_for_its_window_15_s_before_another() {
        assert_eq!(START_GAP_MS, 15_000);
        assert_eq!(open_step(false, Some(0)), OpenStep::Wait);
        assert_eq!(open_step(false, Some(14_999)), OpenStep::Wait);
        assert_eq!(open_step(false, Some(15_000)), OpenStep::Start);
    }
}
