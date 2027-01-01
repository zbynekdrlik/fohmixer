use fohmixer_proto::lock::SeenHold;

use super::*;

fn ids() -> Vec<String> {
    vec!["band-live".into(), "master-live".into()]
}

fn reply(status: u16, body: impl ToString) -> Reply {
    Reply {
        status,
        body: body.to_string().into(),
    }
}

/// The contract's own example, and a lock that is not ours to look at.
fn told() -> Value {
    json!({"now": 1798456860, "next_event": 1798732800, "locks": [
        {"id": "lights", "name": "Lights", "state": "free", "holder": null, "leaving": null},
        {"id": "master-live", "name": "Master Ableton", "machine": "hall", "state": "free",
         "holder": null, "leaving": null},
        {"id": "band-live", "name": "Band Ableton", "machine": "hall", "state": "person",
         "holder": {"who": "sound engineer", "reason": "fohmixer tablet",
                    "since": 1798456860, "until": null},
         "leaving": {"who": "band/driver", "reason": "driver", "since": 1798456000,
                     "until": 1798457800}},
    ]})
}

#[test]
fn the_configured_sets_are_read_in_their_order() {
    let view = view_of(&ids(), &reply(200, told())).unwrap();
    let set = |id: &str, state| SetLock {
        id: id.into(),
        state,
        who: None,
        since: None,
        until: None,
    };
    let band = SetLock {
        who: Some("sound engineer".into()),
        since: Some(1798456860),
        ..set("band-live", LockState::Person)
    };
    assert_eq!(view.sets, [band, set("master-live", LockState::Free)]);
    assert_eq!(view.error, None);

    let mut program = told();
    program["locks"][2]["state"] = json!("program");
    program["locks"][2]["holder"]["until"] = json!(1798457800);
    let view = view_of(&ids(), &reply(200, program)).unwrap();
    assert_eq!(view.sets[0].state, LockState::Program);
    assert_eq!(view.sets[0].until, Some(1798457800));
}

#[test]
fn an_event_that_runs_past_its_plan_is_still_an_event() {
    // dcontroller's answer of 1.1.2027, 00:00 to 00:05: the service ran on
    // after its planned end, so its holder has no beginning and no end.
    let mut over = told();
    over["locks"][2]["state"] = json!("event");
    over["locks"][2]["holder"] =
        json!({"who": "service", "reason": "event", "since": null, "until": null});
    let view = view_of(&ids(), &reply(200, over)).unwrap();
    assert_eq!(
        view.sets[0],
        SetLock {
            id: "band-live".into(),
            state: LockState::Event,
            who: Some("service".into()),
            since: None,
            until: None,
        }
    );
}

#[test]
fn what_does_not_read_is_never_free() {
    let changed = |at: &str, to: Value| {
        let mut told = told();
        *told.pointer_mut(at).unwrap() = to;
        reply(200, told)
    };
    for (answer, says) in [
        (reply(500, "it does not know yet"), "HTTP 500: it does not"),
        (reply(200, "<html>"), "not the expected JSON"),
        (reply(200, json!({"locks": []})), "no lock \"band-live\""),
        (changed("/locks/2/id", json!("x")), "no lock \"band-live\""),
        (changed("/locks/2/holder", Value::Null), "held by nobody"),
        (
            changed("/locks/2/state", json!("dance")),
            "not the expected",
        ),
    ] {
        let why = view_of(&ids(), &answer).unwrap_err();
        assert!(why.contains(says), "{why}");
    }
}

#[test]
fn a_press_takes_every_set_and_gives_back_what_the_page_saw() {
    let take = |id: &str| json!({"lock": id, "held": true, "who": "sound engineer", "by": "fohmixer tablet"});
    assert_eq!(
        asks_of(&ids(), &LockPress::Take).unwrap(),
        [take("band-live"), take("master-live")]
    );
    let seen = |id: &str| SeenHold {
        id: id.into(),
        since: 7,
    };
    assert_eq!(
        asks_of(&ids(), &LockPress::Give(vec![seen("master-live")])).unwrap(),
        [
            json!({"lock": "master-live", "held": false, "who": "sound engineer",
                    "by": "fohmixer tablet", "since": 7})
        ]
    );
    let wrong = |holds| asks_of(&ids(), &LockPress::Give(holds)).unwrap_err();
    assert_eq!(wrong(vec![]), "nothing to give back");
    assert_eq!(
        wrong(vec![seen("band-live"), seen("lights")]),
        "there is no lock \"lights\""
    );
}

#[test]
fn it_looks_every_two_seconds_and_waits_four_for_an_answer() {
    assert_eq!((EVERY.as_millis(), LIMIT.as_millis()), (2000, 4000));
    assert_eq!(unknown().error.as_deref(), Some("not read yet"));
    assert_eq!(unknown().sets, []);
}
