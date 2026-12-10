use super::*;

fn pending(control: &str, at: f64) -> Pending {
    Pending {
        page: "/".into(),
        control: control.into(),
        label: None,
        action: Action::Press,
        live: Some(true),
        at,
    }
}

#[test]
fn the_uses_are_a_press_a_change_and_a_submit() {
    assert_eq!(action_of("pointerdown"), Some(Action::Press));
    assert_eq!(action_of("change"), Some(Action::Change));
    assert_eq!(action_of("submit"), Some(Action::Submit));
    assert_eq!(action_of("click"), None);
    assert_eq!(action_of("pointerup"), None);
    for event in EVENTS {
        assert!(action_of(event).is_some(), "{event}");
    }
}

#[test]
fn a_controls_id_is_its_own_testid_or_its_tag_marked_missing() {
    assert_eq!(control_id(Some("mute"), "DIV"), "mute");
    assert_eq!(control_id(Some(" solo "), "BUTTON"), "solo");
    assert_eq!(control_id(None, "BUTTON"), "?button");
    assert_eq!(control_id(Some("  "), "INPUT"), "?input");
    assert!(is_missing("?button"));
    assert!(!is_missing("mute"));
}

#[test]
fn a_missing_id_is_warned_with_its_tag_and_class() {
    assert_eq!(
        missing_text("?button", ""),
        "UI usage: a control has no data-testid (?button)"
    );
    assert_eq!(
        missing_text("?div", " btn wide "),
        "UI usage: a control has no data-testid (?div, class \"btn wide\")"
    );
}

#[test]
fn a_page_is_its_path_and_the_surface_page_it_lies_on() {
    assert_eq!(page_of("/", None), "/");
    assert_eq!(page_of("", None), "/");
    assert_eq!(page_of("/", Some("drums")), "/#drums");
    assert_eq!(page_of("/login", Some(" ")), "/login");
}

#[test]
fn a_label_is_the_nearest_label_else_the_track() {
    assert_eq!(label_of(Some("Vox 1"), Some("Vox")), Some("Vox 1".into()));
    assert_eq!(
        label_of(None, Some(" Stems grp# ")),
        Some("Stems grp#".into())
    );
    assert_eq!(label_of(Some(" "), Some("Bass")), Some("Bass".into()));
    assert_eq!(label_of(None, None), None);
    assert_eq!(label_of(Some(""), Some("")), None);
}

#[test]
fn the_selector_takes_every_kind_of_control() {
    for part in [
        "[data-keys]",
        "button",
        "a[href]",
        "input",
        "select",
        "textarea",
        "[role=button]",
        "[role=tab]",
        "[role=switch]",
        "[role=option]",
        "[role=menuitem]",
    ] {
        assert!(CONTROL.split(", ").any(|p| p.trim() == part), "{part}");
    }
    assert_eq!(SEND_AFTER_MS, 2000);
    assert_eq!(MAX_PENDING, 1000);
    assert_eq!(RETRY_MAX_MS, 60_000);
    assert_eq!(BACKLOG_MS, 20_000);
    assert_eq!(SEND_DEADLINE_MS, 20_000);
    assert_eq!(BATCH_MAX_BYTES, 49_152);
}

#[test]
fn a_uses_fields_are_cut_to_64_characters() {
    let long = "ž".repeat(100);
    assert_eq!(cut(&long).chars().count(), 64);
    assert_eq!(cut("mute"), "mute");
    assert_eq!(cut(&"x".repeat(64)), "x".repeat(64));
    let mut queue = Queue::default();
    let mut used = pending(&long, 0.0);
    used.page = long.clone();
    used.label = Some(long.clone());
    used.action = Action::Change;
    used.live = None;
    queue.push(used);
    let batch = queue.take(7.0, false).unwrap();
    let one = &batch.uses[0];
    assert_eq!(one.control.chars().count(), 64);
    assert_eq!(one.page.chars().count(), 64);
    assert_eq!(one.label.as_deref().map(|l| l.chars().count()), Some(64));
    assert_eq!(one.action, Action::Change);
    assert_eq!(one.live, None);
    assert_eq!(one.age_ms, 7.0);
}

#[test]
fn a_batch_of_long_uses_stays_within_its_byte_bound() {
    let mut queue = Queue::default();
    let long = "😀".repeat(64);
    for i in 0..MAX_USES {
        let mut used = pending(&format!("{i}{long}"), 0.0);
        used.page = long.clone();
        used.label = Some(long.clone());
        queue.push(used);
    }
    let batch = queue.take(0.0, false).unwrap();
    let body = serde_json::to_string(&batch).unwrap();
    assert!(body.len() <= BATCH_MAX_BYTES, "{}", body.len());
    // Near the bound: one more use would pass it.
    let one = serde_json::to_string(&batch.uses[0]).unwrap().len();
    assert!(
        body.len() + one + 1 > BATCH_MAX_BYTES - 128,
        "{}",
        body.len()
    );
    let n = batch.uses.len();
    assert!(n > 1 && n < MAX_USES, "{n}");
    assert_eq!(queue.len(), MAX_USES - n);
    // The rest goes next, in order.
    assert!(queue.sent(true));
    let next = queue.take(0.0, false).unwrap();
    assert!(next.uses[0].control.starts_with(&format!("{n}")));
}

#[test]
fn one_send_is_armed_at_a_time_and_none_while_a_batch_flies() {
    let mut queue = Queue::default();
    assert!(queue.arm());
    assert!(!queue.arm());
    queue.fired();
    assert!(queue.arm());
    queue.fired();
    assert!(queue.push(pending("a", 0.0)));
    queue.take(0.0, false).unwrap();
    // A use while the batch flies arms nothing: the answer arms the next.
    assert!(!queue.push(pending("b", 0.0)));
    assert!(queue.sent(false));
    assert!(!queue.push(pending("c", 0.0)));
}

#[test]
fn a_form_field_counts_its_change_only() {
    for tag in ["INPUT", "SELECT", "TEXTAREA", "select"] {
        assert!(!counts(Action::Press, tag, None), "{tag}");
        assert!(counts(Action::Change, tag, None), "{tag}");
        assert!(counts(Action::Submit, tag, None), "{tag}");
    }
    assert!(!counts(Action::Press, "INPUT", Some("text")));
    assert!(!counts(Action::Press, "INPUT", Some("checkbox")));
    // An input that fires no change counts its press.
    for kind in ["button", "SUBMIT", "reset", "image"] {
        assert!(counts(Action::Press, "INPUT", Some(kind)), "{kind}");
    }
    for tag in ["BUTTON", "DIV", "A"] {
        assert!(counts(Action::Press, tag, None), "{tag}");
        assert!(counts(Action::Change, tag, None), "{tag}");
    }
}

#[test]
fn the_first_unsent_use_arms_the_send_and_a_batch_carries_each_age() {
    let mut queue = Queue::default();
    assert!(queue.is_empty());
    assert_eq!(queue.take(10.0, false), None);
    assert!(queue.push(pending("mute", 100.0)));
    assert!(!queue.push(pending("solo", 150.0)));
    assert_eq!(queue.len(), 2);
    let batch = queue.take(1100.0, true).unwrap();
    assert!(batch.automation);
    assert_eq!(batch.uses.len(), 2);
    assert_eq!(batch.uses[0].control, "mute");
    assert_eq!(batch.uses[0].age_ms, 1000.0);
    assert_eq!(batch.uses[1].age_ms, 950.0);
    assert_eq!(batch.uses[0].live, Some(true));
    assert_eq!(batch.uses[0].page, "/");
    assert_eq!(batch.uses[0].label, None);
    assert_eq!(batch.uses[0].action, Action::Press);
    assert_eq!((batch.failed, batch.dropped), (0, 0));
    assert!(queue.is_empty());
    assert!(queue.flying());
    // Nothing more goes while it is on its way, and a use then arms
    // nothing (the answer arms the next send).
    assert!(!queue.push(pending("next", 1200.0)));
    assert_eq!(queue.take(1300.0, false), None);
    assert!(queue.sent(true));
    assert!(!queue.flying());
    // A clock that went back never gives a negative age.
    assert_eq!(queue.take(400.0, false).unwrap().uses[0].age_ms, 0.0);
    assert!(!queue.sent(true));
    assert_eq!(queue.take(500.0, false), None);
}

#[test]
fn a_failed_send_puts_its_batch_back_first_and_the_next_batch_reports_it() {
    let mut queue = Queue::default();
    queue.push(pending("a", 0.0));
    queue.push(pending("b", 1.0));
    assert_eq!(queue.take(10.0, false).unwrap().uses.len(), 2);
    queue.push(pending("c", 2.0));
    // Failed: back in front of the newer one, in order.
    assert!(queue.sent(false));
    assert!(!queue.flying());
    assert_eq!(queue.len(), 3);
    assert_eq!(queue.dropped(), 0);
    let again = queue.take(20.0, false).unwrap();
    let ids: Vec<&str> = again.uses.iter().map(|u| u.control.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
    assert_eq!((again.failed, again.dropped), (1, 0));
    // Failed again: the report grows until a batch is taken.
    assert!(queue.sent(false));
    assert_eq!(queue.take(30.0, false).unwrap().failed, 2);
    // A failure while it flies is the next batch's.
    assert!(!queue.sent(true));
    queue.push(pending("d", 40.0));
    assert_eq!(queue.take(50.0, false).unwrap().failed, 0);
}

#[test]
fn a_failed_send_keeps_at_most_1000_and_counts_the_newest_dropped() {
    let mut queue = Queue::default();
    for i in 0..MAX_PENDING {
        queue.push(pending(&format!("c{i}"), i as f64));
    }
    let first = queue.take(5000.0, false).unwrap();
    assert_eq!(first.uses.len(), MAX_USES);
    assert_eq!(first.uses[0].control, "c0");
    assert_eq!(
        first.uses[MAX_USES - 1].control,
        format!("c{}", MAX_USES - 1)
    );
    // Room again while it flies.
    for i in 0..MAX_USES {
        queue.push(pending(&format!("n{i}"), 0.0));
    }
    assert_eq!(queue.len(), MAX_PENDING);
    assert_eq!(queue.dropped(), 0);
    assert!(queue.sent(false));
    assert_eq!(queue.len(), MAX_PENDING);
    assert_eq!(queue.dropped(), MAX_USES as u64);
    let again = queue.take(6000.0, false).unwrap();
    assert_eq!(again.uses[0].control, "c0");
    assert_eq!((again.failed, again.dropped), (1, MAX_USES as u64));
    // Taken: the report is done.
    assert!(queue.sent(true));
    assert_eq!(queue.take(7000.0, false).unwrap().dropped, 0);
}

#[test]
fn a_full_queue_drops_the_newer_uses_and_counts_them() {
    let mut queue = Queue::default();
    for i in 0..MAX_PENDING + 3 {
        queue.push(pending(&format!("c{i}"), i as f64));
    }
    assert_eq!(queue.len(), MAX_PENDING);
    assert!(!queue.is_empty());
    assert_eq!(queue.dropped(), 3);
    let batch = queue.take(5000.0, false).unwrap();
    assert_eq!(batch.dropped, 3);
    assert_eq!(batch.uses[0].control, "c0");
    assert_eq!(queue.len(), MAX_PENDING - MAX_USES);
    // Room again: the next use is held (not the first unsent one).
    assert!(!queue.push(pending("next", 1.0)));
    assert_eq!(queue.dropped(), 3);
}

#[test]
fn the_wait_doubles_with_each_failure_up_to_a_minute() {
    let mut queue = Queue::default();
    assert_eq!(queue.retry_ms(), SEND_AFTER_MS);
    assert_eq!(queue.next_ms(true), None);
    assert_eq!(queue.next_ms(false), None);
    queue.push(pending("a", 0.0));
    let mut waits = Vec::new();
    for _ in 0..8 {
        queue.take(0.0, false).unwrap();
        queue.sent(false);
        waits.push(queue.next_ms(false).unwrap());
    }
    assert_eq!(
        waits,
        [2000, 4000, 8000, 16_000, 32_000, 60_000, 60_000, 60_000]
    );
    assert_eq!(queue.retry_ms(), 60_000);
    // A batch taken starts the count over; more waiting goes at the
    // backlog's pace.
    queue.take(0.0, false).unwrap();
    queue.push(pending("b", 0.0));
    assert!(queue.sent(true));
    assert_eq!(queue.retry_ms(), SEND_AFTER_MS);
    assert_eq!(queue.next_ms(true), Some(BACKLOG_MS));
    assert_eq!(queue.next_ms(false), Some(SEND_AFTER_MS));
}

/// A use whose text in a batch is exactly `len` bytes long (at `at` 0,
/// taken at 0).
fn sized(len: usize) -> Pending {
    let text = |p: &Pending| {
        serde_json::to_string(&Use {
            page: p.page.clone(),
            control: p.control.clone(),
            label: p.label.clone(),
            action: p.action,
            age_ms: 0.0,
            live: p.live,
        })
        .unwrap()
        .len()
    };
    let mut used = pending("", 0.0);
    used.page = String::new();
    used.label = Some(String::new());
    let extra = len - text(&used);
    // Up to 128 bytes a field: two-byte characters past 64.
    let fill = |bytes: usize| {
        let wide = bytes.saturating_sub(64);
        format!("{}{}", "é".repeat(wide), "x".repeat(bytes - 2 * wide))
    };
    let parts = [extra / 3, extra / 3, extra - 2 * (extra / 3)];
    used.page = fill(parts[0]);
    used.control = fill(parts[1]);
    used.label = Some(fill(parts[2]));
    assert_eq!(text(&used), len);
    used
}

/// How many uses of `len` bytes a batch takes from a full queue.
fn batch_of(len: usize) -> usize {
    let mut queue = Queue::default();
    for _ in 0..MAX_USES {
        queue.push(sized(len));
    }
    queue.take(0.0, false).unwrap().uses.len()
}

#[test]
fn a_batch_counts_each_uses_text_and_its_comma_up_to_exactly_its_bound() {
    // 128 uses of 382 bytes and their commas fill the bound exactly
    // (128 + 128 × 383 = 49 152): the last one still fits.
    assert_eq!(ENVELOPE_BYTES + 128 * 383, BATCH_MAX_BYTES);
    assert_eq!(batch_of(382), 128);
    // With 256 bytes a use and its comma, 191 fit (without the comma 192).
    assert_eq!(batch_of(255), 191);
    // Short uses: 200 at most.
    assert_eq!(batch_of(100), MAX_USES);
}
