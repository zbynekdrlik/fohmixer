use super::*;
use std::time::Duration;

/// 2026-12-10 10:00:00 UTC.
const T0: i64 = 1_796_896_800_000;
const DAY: i64 = 86_400_000;

fn used(page: &str, control: &str, label: Option<&str>, action: Action) -> Use {
    Use {
        page: page.into(),
        control: control.into(),
        label: label.map(str::to_string),
        action,
        age_ms: 0.0,
        live: None,
    }
}

fn line(ts: i64, control: &str, label: Option<&str>, live: Option<bool>, auto: bool) -> UsageLine {
    UsageLine {
        ts,
        page: "/".into(),
        control: control.into(),
        label: label.map(str::to_string),
        action: Action::Press,
        live,
        auto,
    }
}

#[test]
fn the_limits_are_400_days_16_mb_and_a_queue_of_4096() {
    assert_eq!(KEEP_DAYS, 400);
    assert_eq!(DAY_CAP, 16_777_216);
    assert_eq!(QUEUE, 4096);
    assert_eq!(FOLDER, "usage");
    assert_eq!(STEM, "usage");
    assert_eq!(
        LIMITS,
        Limits {
            keep_days: 400,
            day_cap: 16_777_216
        }
    );
    assert_eq!(DAY_MS, DAY);
}

#[test]
fn a_use_is_stamped_with_the_hubs_clock_minus_its_age() {
    assert_eq!(stamp(T0, 0.0), T0);
    assert_eq!(stamp(T0, 1500.7), T0 - 1500);
    // Never in the future, never older than the bound.
    assert_eq!(stamp(T0, -50.0), T0);
    assert_eq!(stamp(T0, 600_000.0), T0 - 600_000);
    assert_eq!(stamp(T0, 9e12), T0 - 600_000);
    assert_eq!(stamp(T0, f64::NAN), T0);
    assert_eq!(stamp(T0, f64::INFINITY), T0);
}

#[test]
fn a_use_keeps_its_fields_cleaned_and_cut() {
    let mut u = used(" /#drums ", "mu\nte", Some("Vox\u{1b} 1"), Action::Change);
    u.age_ms = 20.0;
    u.live = Some(true);
    assert_eq!(
        line_of(u, true, T0),
        Some(UsageLine {
            ts: T0 - 20,
            page: "/#drums".into(),
            control: "mute".into(),
            label: Some("Vox 1".into()),
            action: Action::Change,
            live: Some(true),
            auto: true,
        })
    );
    let long = "x".repeat(100);
    let cut = line_of(used(&long, &long, Some(&long), Action::Press), false, T0).unwrap();
    assert_eq!(cut.page.chars().count(), 65);
    assert!(cut.control.ends_with('…'));
    assert_eq!(cut.label.as_ref().unwrap().chars().count(), 65);
    assert!(!cut.auto);
}

#[test]
fn a_use_without_a_page_or_a_control_is_not_kept_and_an_empty_label_is_none() {
    assert_eq!(
        line_of(used(" ", "mute", None, Action::Press), false, T0),
        None
    );
    assert_eq!(
        line_of(used("/", "\n", None, Action::Press), false, T0),
        None
    );
    let blank = line_of(used("/", "mute", Some("  "), Action::Press), false, T0).unwrap();
    assert_eq!(blank.label, None);
}

#[test]
fn a_batch_keeps_its_first_200_uses_marked_as_its_page_runs() {
    let mut uses: Vec<Use> = (0..250)
        .map(|i| used("/", &format!("c{i}"), None, Action::Press))
        .collect();
    uses[0].control = String::new();
    let lines = lines_of(
        UsageBatch {
            automation: true,
            uses,
            failed: 0,
            dropped: 0,
        },
        T0,
    );
    // The first 200, the one without an id left out.
    assert_eq!(lines.len(), 199);
    assert_eq!(lines[0].control, "c1");
    assert_eq!(lines.last().unwrap().control, "c199");
    assert!(lines.iter().all(|l| l.auto));
}

#[test]
fn a_summary_asks_for_one_to_400_days() {
    assert_eq!(days_of(None), Some(400));
    assert_eq!(days_of(Some(1)), Some(1));
    assert_eq!(days_of(Some(400)), Some(400));
    assert_eq!(days_of(Some(0)), None);
    assert_eq!(days_of(Some(401)), None);
    assert!(wants_automation(Some("1")));
    assert!(wants_automation(Some("true")));
    assert!(!wants_automation(Some("0")));
    assert!(!wants_automation(Some("yes")));
    assert!(!wants_automation(None));
}

#[test]
fn a_window_starts_at_its_first_days_midnight() {
    let midnight = T0 - 10 * 3_600_000;
    assert_eq!(window(1, T0), (midnight, T0));
    assert_eq!(window(3, T0), (midnight - 2 * DAY, T0));
    assert_eq!(window(1, midnight), (midnight, midnight));
}

#[test]
fn a_tally_counts_each_control_its_days_its_ends_its_live_uses_and_actions() {
    let mut tally = Tally::new(T0 - 5 * DAY, T0, false);
    tally.add(&line(
        T0 - 2 * DAY,
        "mute",
        Some("Vox 1"),
        Some(true),
        false,
    ));
    tally.add(&line(
        T0 - 2 * DAY + 10,
        "mute",
        Some("Vox 1"),
        Some(false),
        false,
    ));
    let mut changed = line(T0 - 3 * DAY, "mute", Some("Vox 1"), None, false);
    changed.action = Action::Change;
    tally.add(&changed);
    tally.add(&line(T0, "mute", Some("Vox 2"), Some(true), false));
    tally.add(&line(T0 - 1, "solo", None, None, false));
    tally.add(&line(T0 - 1, "solo", None, None, false));
    let controls = tally.controls();
    assert_eq!(controls.len(), 3);
    let vox1 = &controls[0];
    assert_eq!(
        (vox1.control.as_str(), vox1.label.as_deref()),
        ("mute", Some("Vox 1"))
    );
    assert_eq!(vox1.page, "/");
    assert_eq!(vox1.count, 3);
    assert_eq!(vox1.days, 2);
    assert_eq!(vox1.first_ms, T0 - 3 * DAY);
    assert_eq!(vox1.last_ms, T0 - 2 * DAY + 10);
    assert_eq!(vox1.live, 1);
    assert_eq!(vox1.actions.get("press"), Some(&2));
    assert_eq!(vox1.actions.get("change"), Some(&1));
    // The most used first; an equal count by key.
    assert_eq!(controls[1].control, "solo");
    assert_eq!(controls[1].count, 2);
    assert_eq!(controls[1].days, 1);
    assert_eq!(controls[2].label.as_deref(), Some("Vox 2"));
    assert_eq!(controls[2].live, 1);
}

#[test]
fn a_tally_leaves_out_uses_outside_its_window_and_automations_unless_asked() {
    let edge = |automation| {
        let mut tally = Tally::new(T0 - DAY, T0, automation);
        tally.add(&line(T0 - DAY - 1, "early", None, None, false));
        tally.add(&line(T0 + 1, "late", None, None, false));
        tally.add(&line(T0 - DAY, "first", None, None, false));
        tally.add(&line(T0, "last", None, None, false));
        tally.add(&line(T0 - 5, "test", None, None, true));
        tally
            .controls()
            .into_iter()
            .map(|c| c.control)
            .collect::<Vec<_>>()
    };
    assert_eq!(edge(false), vec!["first", "last"]);
    assert_eq!(edge(true), vec!["first", "last", "test"]);
}

#[test]
fn a_line_reads_back_as_written_and_a_torn_one_does_not() {
    let l = line(T0, "mute", Some("Vox 1"), Some(true), true);
    let text = l.text();
    assert!(text.contains(r#""action":"press""#), "{text}");
    assert!(text.contains(r#""auto":true"#), "{text}");
    assert_eq!(UsageLine::parse(&text), Some(l));
    assert_eq!(UsageLine::parse(&text[..text.len() - 3]), None);
}

#[test]
fn the_notes_say_a_cap_and_the_first_drop_only() {
    let date = day_files::date_of(T0);
    assert_eq!(
        cap_note(Appended::CapReached, date).as_deref(),
        Some("UI usage: the day file of 2026-12-10 reached its cap; nothing more is kept that day")
    );
    for other in [Appended::Written, Appended::Capped, Appended::Failed] {
        assert_eq!(cap_note(other, date), None);
    }
    assert!(drop_note(0).is_some());
    assert_eq!(drop_note(1), None);
}

#[test]
fn a_full_queue_counts_its_uses_dropped_and_an_off_log_keeps_none() {
    let (log, rx) = UsageLog::channel(None, 2);
    log.record(vec![
        line(T0, "a", None, None, false),
        line(T0, "b", None, None, false),
        line(T0, "c", None, None, false),
    ]);
    assert_eq!(log.dropped(), 1);
    assert_eq!(rx.try_iter().count(), 2);
    let off = UsageLog::off();
    off.record(vec![line(T0, "a", None, None, false)]);
    assert_eq!(off.dropped(), 0);
    assert!(off.summary(1, true, T0).controls.is_empty());
}

#[test]
fn a_peers_uses_past_its_budget_are_refused_and_counted() {
    assert_eq!(USES_MAX, 600);
    assert_eq!(USES_WINDOW, Duration::from_secs(60));
    let log = UsageLog::default();
    let key: IpAddr = "10.0.0.5".parse().unwrap();
    let now = Instant::now();
    let lines = |n: usize| -> Vec<UsageLine> {
        (0..n)
            .map(|i| line(T0, &format!("c{i}"), None, None, false))
            .collect()
    };
    assert_eq!(log.admit(key, now, lines(500), (0, 0)).len(), 500);
    let kept = log.admit(key, now, lines(200), (0, 0));
    assert_eq!(kept.len(), 100);
    // The first ones are kept.
    assert_eq!(kept[0].control, "c0");
    assert_eq!(kept[99].control, "c99");
    assert_eq!(log.admit(key, now, lines(3), (0, 0)).len(), 0);
    let summary = log.summary(1, false, T0);
    assert_eq!(summary.over_budget, 103);
    // Another peer has room of its own; a window over, room again.
    let other: IpAddr = "10.0.0.6".parse().unwrap();
    assert_eq!(log.admit(other, now, lines(2), (0, 0)).len(), 2);
    assert_eq!(log.admit(key, now + USES_WINDOW, lines(1), (0, 0)).len(), 1);
    assert_eq!(log.summary(1, false, T0).over_budget, 103);
}

#[test]
fn a_batch_with_no_use_costs_one_and_its_report_counts_only_within_the_budget() {
    let log = UsageLog::default();
    let key: IpAddr = "10.0.0.7".parse().unwrap();
    let now = Instant::now();
    // 600 empty batches fill the window, their reports counted.
    for _ in 0..USES_MAX {
        assert!(log.admit(key, now, Vec::new(), (1, 2)).is_empty());
    }
    let summary = log.summary(1, false, T0);
    assert_eq!((summary.page_failed, summary.page_dropped), (600, 1200));
    // Past the budget a report is not counted, and no use is refused.
    log.admit(key, now, Vec::new(), (5, 5));
    let summary = log.summary(1, false, T0);
    assert_eq!((summary.page_failed, summary.page_dropped), (600, 1200));
    assert_eq!(summary.over_budget, 0);
}

#[test]
fn the_notes_say_the_first_refusal_and_a_pages_losses() {
    assert_eq!(
        over_note(Grant {
            kept: 0,
            first_over: true
        }),
        Some("UI usage: a peer's uses are over its budget; refused until its window ends")
    );
    assert_eq!(
        over_note(Grant {
            kept: 0,
            first_over: false
        }),
        None
    );
    assert_eq!(report_note(0, 0), None);
    assert_eq!(
        report_note(2, 0).as_deref(),
        Some("UI usage: a page reports 2 failed sends and 0 dropped uses")
    );
    assert_eq!(
        report_note(0, 5).as_deref(),
        Some("UI usage: a page reports 0 failed sends and 5 dropped uses")
    );
}

#[test]
fn a_pages_reported_losses_are_counted_each_cut_to_a_bound() {
    let batch = |failed: u64, dropped: u64| UsageBatch {
        automation: false,
        uses: Vec::new(),
        failed,
        dropped,
    };
    assert_eq!(report_of(&batch(3, 4)), (3, 4));
    assert_eq!(
        report_of(&batch(u64::MAX, REPORT_MAX + 1)),
        (REPORT_MAX, REPORT_MAX)
    );
    assert_eq!(report_of(&batch(REPORT_MAX, 0)), (REPORT_MAX, 0));
    let log = UsageLog::default();
    let key: IpAddr = "10.0.0.8".parse().unwrap();
    let now = Instant::now();
    let one = vec![line(T0, "a", None, None, false)];
    log.admit(key, now, one.clone(), report_of(&batch(3, 4)));
    log.admit(key, now, one, report_of(&batch(1, u64::MAX)));
    let summary = log.summary(1, false, T0);
    assert_eq!(summary.page_failed, 4);
    assert_eq!(summary.page_dropped, 4 + REPORT_MAX);
    // A batch that does not read is counted.
    assert_eq!(summary.unreadable, 0);
    log.unreadable();
    assert_eq!(log.summary(1, false, T0).unreadable, 1);
}

#[test]
fn a_tally_counts_at_most_10000_controls_and_the_rest_as_overflow() {
    assert_eq!(MAX_CONTROLS, 10_000);
    let mut tally = Tally::new(T0, T0 + DAY, false);
    for i in 0..MAX_CONTROLS {
        tally.add(&line(T0, &format!("c{i}"), None, None, false));
    }
    assert_eq!(tally.overflow(), 0);
    // A control already counted still counts past the cap.
    tally.add(&line(T0, "c0", None, None, false));
    assert_eq!(tally.overflow(), 0);
    // New ones only overflow, each use once.
    tally.add(&line(T0, "new", None, None, false));
    tally.add(&line(T0, "new", None, None, false));
    // A use outside the window or automation's is no overflow.
    tally.add(&line(T0 - 1, "old", None, None, false));
    tally.add(&line(T0, "auto", None, None, true));
    assert_eq!(tally.overflow(), 2);
    let controls = tally.controls();
    assert_eq!(controls.len(), MAX_CONTROLS);
    assert_eq!(controls[0].control, "c0");
    assert_eq!(controls[0].count, 2);
}

/// Waits until the writer wrote `n` lines into `dir`'s files.
fn written(dir: &Path, n: usize) {
    for _ in 0..200 {
        let lines: usize = std::fs::read_dir(dir)
            .map(|entries| {
                entries
                    .flatten()
                    .map(|e| {
                        std::fs::read_to_string(e.path())
                            .map(|t| t.lines().count())
                            .unwrap_or(0)
                    })
                    .sum()
            })
            .unwrap_or(0);
        if lines >= n {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the writer never wrote {n} lines");
}

#[test]
fn the_writer_keeps_each_use_in_its_days_file_and_the_summary_reads_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let usage = dir.path().join(FOLDER);
    let (log, writer) = UsageLog::start_with(usage.clone(), LIMITS).unwrap();
    log.record(vec![
        line(T0 - 2 * DAY, "mute", Some("Vox 1"), Some(true), false),
        line(T0 - DAY, "mute", Some("Vox 1"), None, false),
        line(T0, "solo", None, None, true),
    ]);
    written(&usage, 3);
    for (date, count) in [("2026-12-08", 1), ("2026-12-09", 1), ("2026-12-10", 1)] {
        let text = std::fs::read_to_string(usage.join(format!("usage-{date}.jsonl"))).unwrap();
        assert_eq!(text.lines().count(), count, "{date}");
    }
    // A torn line is skipped and counted, never the rest of the file.
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(usage.join("usage-2026-12-09.jsonl"))
        .unwrap();
    std::io::Write::write_all(&mut file, b"{\"ts\":1\n").unwrap();
    drop(file);
    let people = log.summary(3, false, T0);
    assert_eq!(people.from_ms, T0 - 2 * DAY - 10 * 3_600_000);
    assert_eq!(people.to_ms, T0);
    assert_eq!(people.days, 3);
    assert!(!people.automation);
    assert_eq!(people.skipped_lines, 1);
    assert_eq!(people.dropped, 0);
    assert_eq!(people.controls.len(), 1);
    assert_eq!(people.controls[0].control, "mute");
    assert_eq!(people.controls[0].count, 2);
    assert_eq!(people.controls[0].days, 2);
    assert_eq!(people.controls[0].live, 1);
    let all = log.summary(3, true, T0);
    assert_eq!(all.controls.len(), 2);
    assert!(all.automation);
    // A window of today only reads today's file.
    let today = log.summary(1, true, T0);
    assert_eq!(today.controls.len(), 1);
    assert_eq!(today.controls[0].control, "solo");
    assert_eq!(today.skipped_lines, 0);
    drop(log);
    writer.join().unwrap();
}

#[test]
fn the_writer_sweeps_day_files_past_400_days_at_start() {
    let dir = tempfile::tempdir().unwrap();
    let usage = dir.path().join(FOLDER);
    std::fs::create_dir_all(&usage).unwrap();
    // The writer sweeps with the real clock's today.
    let today = day_files::today();
    let day = |back: i64| {
        let date = today.checked_sub(time::Duration::days(back)).unwrap();
        usage.join(day_files::file_name(STEM, date))
    };
    let (old, kept) = (day(401), day(399));
    std::fs::write(&old, "x\n").unwrap();
    std::fs::write(&kept, "x\n").unwrap();
    let (log, writer) = UsageLog::start_with(usage.clone(), LIMITS).unwrap();
    drop(log);
    writer.join().unwrap();
    assert!(!old.exists(), "past 400 days: swept at start");
    assert!(kept.exists(), "within 400 days: kept");
}

#[test]
fn start_keeps_its_files_in_the_data_folders_usage() {
    let dir = tempfile::tempdir().unwrap();
    let log = UsageLog::start(dir.path()).unwrap();
    assert_eq!(log.dir.as_deref(), Some(dir.path().join("usage").as_path()));
    assert_eq!(UsageLog::default().dir, None);
}
