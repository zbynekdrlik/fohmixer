use super::*;

const ID: TrimId<'static> = TrimId {
    instance: "band",
    label: "Vox 1",
    device: "Trim IN 1",
};

fn change(ms: i64, old: i16, new: i16, by: ChangeBy) -> Option<TrimChange> {
    Some(TrimChange {
        ms,
        instance: "band".into(),
        label: "Vox 1".into(),
        device: "Trim IN 1".into(),
        old,
        new,
        by,
    })
}

/// The value, what it was and the write not saved yet.
fn state(trims: &KnownTrims) -> (i16, Option<i16>, Option<Unsaved>) {
    let k = trims.get(&ID).unwrap();
    (k.tenths, k.was, k.unsaved)
}

fn opened(now: i16) -> KnownTrims {
    let mut trims = KnownTrims::default();
    assert_eq!(trims.opened(&ID, now, false, 1), None, "the first time");
    trims
}

#[test]
fn a_page_writes_and_the_set_that_kept_it_opens_quietly() {
    let mut trims = opened(-40);
    assert_eq!(trims.written(&ID, 0, 5), change(5, -40, 0, ChangeBy::Page));
    let unsaved = Some(Unsaved { ms: 5, old: -40 });
    assert_eq!(state(&trims), (0, None, unsaved));
    // The hub alone started again: the set was not opened since.
    assert_eq!(trims.opened(&ID, 0, false, 6), None);
    assert_eq!(state(&trims), (0, None, unsaved));
    assert_eq!(trims.opened(&ID, 0, true, 7), None);
    assert_eq!(state(&trims), (0, None, None));
}

#[test]
fn a_reopened_set_with_the_old_trim_says_what_it_was() {
    let mut trims = opened(-40);
    trims.written(&ID, 0, 5);
    assert_eq!(
        trims.opened(&ID, -40, true, 9),
        change(9, 0, -40, ChangeBy::Set)
    );
    assert_eq!(state(&trims), (-40, Some(0), None));
    // It says so until somebody sets the trim, whatever opens meanwhile.
    assert_eq!(trims.opened(&ID, -40, true, 10), None);
    assert_eq!(state(&trims), (-40, Some(0), None));
    assert_eq!(
        trims.opened(&ID, -60, true, 11),
        change(11, -40, -60, ChangeBy::Set)
    );
    assert_eq!(state(&trims), (-60, Some(0), None));
    // Another set with the right one: nothing to say.
    trims.opened(&ID, 0, true, 12);
    assert_eq!(state(&trims), (0, None, None));
}

#[test]
fn a_set_changed_while_the_hub_was_away_says_it_too() {
    let mut trims = opened(-40);
    trims.written(&ID, 0, 5);
    trims.opened(&ID, -40, false, 9);
    assert_eq!(state(&trims), (-40, Some(0), None));
}

#[test]
fn a_page_settles_a_reopened_set_with_any_value() {
    for (now, said) in [
        (0, change(20, -40, 0, ChangeBy::Page)),
        // The one it has: taken as it is, no change and nothing to save.
        (-40, None),
    ] {
        let mut trims = opened(0);
        trims.opened(&ID, -40, true, 9);
        assert_eq!(trims.written(&ID, now, 20), said);
        let unsaved = said.map(|_| Unsaved { ms: 20, old: -40 });
        assert_eq!(state(&trims), (now, None, unsaved));
    }
}

#[test]
fn a_hand_in_live_is_a_change_of_its_own() {
    let mut trims = opened(-40);
    trims.written(&ID, 0, 5);
    assert_eq!(trims.turned(&ID, 0, 6), None, "the same value");
    assert!(state(&trims).2.is_some());
    assert_eq!(trims.turned(&ID, 15, 7), change(7, 0, 15, ChangeBy::Live));
    assert_eq!(state(&trims), (15, None, None));
    trims.opened(&ID, 0, true, 8);
    assert_eq!(state(&trims), (0, Some(15), None));
    trims.turned(&ID, 5, 9);
    assert_eq!(state(&trims), (5, None, None));
}

#[test]
fn each_trim_is_its_own_and_the_file_reads_back() {
    let mut trims = opened(-40);
    let others = [
        TrimId {
            instance: "mbc",
            label: "Vox 1",
            device: "Trim IN 1",
        },
        TrimId {
            instance: "band",
            label: "Vox 2",
            device: "Trim IN 1",
        },
        TrimId {
            instance: "band",
            label: "Vox 1",
            device: "Trim IN 2",
        },
    ];
    for other in &others {
        assert_eq!(trims.get(other), None);
        assert_eq!(trims.opened(other, 10, false, 2), None);
    }
    trims.written(&ID, 0, 5);
    assert!(others.iter().all(|o| trims.get(o).unwrap().tenths == 10));
    let text = serde_json::to_string(&trims).unwrap();
    assert!(text.starts_with('['), "{text}");
    assert_eq!(serde_json::from_str::<KnownTrims>(&text).unwrap(), trims);
}
