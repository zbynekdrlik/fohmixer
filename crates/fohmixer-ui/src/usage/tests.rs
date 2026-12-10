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
    assert_eq!(batch.uses[0].action, Action::Press);
    assert!(queue.is_empty());
    // A clock that went back never gives a negative age.
    assert!(queue.push(pending("mute", 500.0)));
    assert_eq!(queue.take(400.0, false).unwrap().uses[0].age_ms, 0.0);
}

#[test]
fn a_batch_takes_the_oldest_200_and_a_full_queue_drops_and_counts() {
    let mut queue = Queue::default();
    for i in 0..MAX_PENDING + 3 {
        queue.push(pending(&format!("c{i}"), i as f64));
    }
    assert_eq!(queue.len(), MAX_PENDING);
    assert!(!queue.is_empty());
    assert_eq!(queue.dropped(), 3);
    let first = queue.take(5000.0, false).unwrap();
    assert_eq!(first.uses.len(), MAX_USES);
    assert_eq!(first.uses[0].control, "c0");
    assert_eq!(
        first.uses[MAX_USES - 1].control,
        format!("c{}", MAX_USES - 1)
    );
    assert_eq!(queue.len(), MAX_PENDING - MAX_USES);
    // Room again: the next use is held (not the first unsent one).
    assert!(!queue.push(pending("next", 1.0)));
    assert_eq!(queue.dropped(), 3);
}
