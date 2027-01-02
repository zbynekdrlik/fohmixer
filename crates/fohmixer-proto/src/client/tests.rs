use super::*;
use crate::sectors::{SectorId, SectorLayout};
use crate::strip_marks::StripMarks;
use serde_json::json;

fn round_trip_client(msg: ClientMsg, wire: Value) {
    assert_eq!(serde_json::to_value(&msg).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ClientMsg>(wire).unwrap(), msg);
}

fn round_trip_server(msg: ServerMsg, wire: Value) {
    assert_eq!(serde_json::to_value(&msg).unwrap(), wire);
    assert_eq!(serde_json::from_value::<ServerMsg>(wire).unwrap(), msg);
}

#[test]
fn client_messages_round_trip() {
    round_trip_client(
        ClientMsg::Cmd {
            id: "c1".into(),
            instance: "band".into(),
            commands: vec![LiveCommand {
                target: json!("live_set tracks 0"),
                name: "get_prop".into(),
                args: json!({"prop": "name"}),
            }],
        },
        json!({"type": "cmd", "id": "c1", "instance": "band",
               "commands": [{"target": "live_set tracks 0", "name": "get_prop", "args": {"prop": "name"}}]}),
    );
    round_trip_client(
        ClientMsg::Sub {
            instance: "band".into(),
            target: "live_set tracks 0 mixer_device volume".into(),
            prop: "value".into(),
            display: true,
        },
        json!({"type": "sub", "instance": "band", "target": "live_set tracks 0 mixer_device volume",
               "prop": "value", "display": true}),
    );
    round_trip_client(
        ClientMsg::Unsub { sub: "k".into() },
        json!({"type": "unsub", "sub": "k"}),
    );
    round_trip_client(
        ClientMsg::SetHub {
            key: HUB_STAGE_AUT.into(),
            value: json!(true),
        },
        json!({"type": "set_hub", "key": "stage_aut", "value": true}),
    );
    round_trip_client(
        ClientMsg::Set {
            instance: "band".into(),
            target: "live_set tracks 0 mixer_device volume".into(),
            prop: "value".into(),
            value: json!(0.85),
            seq: 41,
            t: 1_790_000_000_123.5,
            is_final: true,
        },
        json!({"type": "set", "instance": "band", "target": "live_set tracks 0 mixer_device volume",
               "prop": "value", "value": 0.85, "seq": 41, "t": 1_790_000_000_123.5, "final": true}),
    );
    round_trip_client(
        ClientMsg::Ping {
            n: 7,
            t: 1_790_000_000_000.25,
            rtt: Some(12.5),
            rtt_n: Some(5),
        },
        json!({"type": "ping", "n": 7, "t": 1_790_000_000_000.25, "rtt": 12.5, "rtt_n": 5}),
    );
    round_trip_client(
        ClientMsg::Trace {
            events: vec![json!({"ev": "dropout", "t": 5_000.5, "ms": 420.0,
                                "socket_lost": false, "rtts": [12.0, 14.5]})],
        },
        json!({"type": "trace", "events": [{"ev": "dropout", "t": 5_000.5, "ms": 420.0,
                                            "socket_lost": false, "rtts": [12.0, 14.5]}]}),
    );
    // The first ping has no round trip yet: no `rtt` on the wire.
    round_trip_client(
        ClientMsg::Ping {
            n: 0,
            t: 5.0,
            rtt: None,
            rtt_n: None,
        },
        json!({"type": "ping", "n": 0, "t": 5.0}),
    );
}

#[test]
fn a_set_needs_its_sequence_clock_and_final_flag() {
    let full = json!({"type": "set", "instance": "band", "target": "live_set", "prop": "tempo",
                      "value": 120, "seq": 1, "t": 2.0, "final": false});
    assert!(serde_json::from_value::<ClientMsg>(full.clone()).is_ok());
    for missing in ["seq", "t", "final", "value"] {
        let mut wire = full.clone();
        wire.as_object_mut().unwrap().remove(missing);
        assert!(
            serde_json::from_value::<ClientMsg>(wire).is_err(),
            "a set without {missing}"
        );
    }
    // A protocol 1 ping (no number, no time) is not protocol 2.
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "ping"})).is_err());
}

#[test]
fn ack_items_carry_one_outcome_each() {
    assert_eq!(
        serde_json::to_value(AckItem::applied(
            "band|live_set|tempo",
            3,
            Some(json!(120.0))
        ))
        .unwrap(),
        json!({"key": "band|live_set|tempo", "seq": 3, "value": 120.0})
    );
    assert_eq!(
        serde_json::to_value(AckItem::applied("k", 4, None)).unwrap(),
        json!({"key": "k", "seq": 4})
    );
    assert_eq!(
        serde_json::to_value(AckItem::failed("k", 5, "no result within 3 s")).unwrap(),
        json!({"key": "k", "seq": 5, "error": "no result within 3 s"})
    );
    assert_eq!(
        serde_json::to_value(AckItem::superseded("k", 6)).unwrap(),
        json!({"key": "k", "seq": 6, "superseded": true})
    );
    // Missing fields read as none / not superseded.
    assert_eq!(
        serde_json::from_value::<AckItem>(json!({"key": "k", "seq": 4})).unwrap(),
        AckItem::applied("k", 4, None)
    );
    assert_eq!(
        serde_json::from_value::<AckItem>(json!({"key": "k", "seq": 6, "superseded": true}))
            .unwrap(),
        AckItem::superseded("k", 6)
    );
}

#[test]
fn optional_client_fields_have_defaults() {
    let sub: ClientMsg = serde_json::from_value(
        json!({"type": "sub", "instance": "band", "target": "live_set", "prop": "is_playing"}),
    )
    .unwrap();
    assert!(matches!(sub, ClientMsg::Sub { display: false, .. }));
    let cmd: ClientMsg =
        serde_json::from_value(json!({"type": "cmd", "id": "x", "instance": "band",
        "commands": [{"target": {"$ref": "live_1"}, "name": "start_playing"}]}))
        .unwrap();
    let ClientMsg::Cmd { commands, .. } = cmd else {
        panic!("a cmd")
    };
    assert_eq!(commands[0].args, Value::Null);
    assert_eq!(commands[0].target, json!({"$ref": "live_1"}));
    assert!(serde_json::from_value::<ClientMsg>(json!({"type": "nope"})).is_err());
}

#[test]
fn server_messages_round_trip() {
    round_trip_server(
        ServerMsg::Hello {
            proto: UI_PROTO,
            build: "0.1.0".into(),
            min_client_proto: MIN_CLIENT_PROTO,
            policy: Some("0123456789abcdef".into()),
            role: None,
            review: false,
        },
        json!({"type": "hello", "proto": 2, "build": "0.1.0", "min_client_proto": 2,
            "policy": "0123456789abcdef"}),
    );
    round_trip_server(
        ServerMsg::Hello {
            proto: UI_PROTO,
            build: "0.1.0".into(),
            min_client_proto: MIN_CLIENT_PROTO,
            policy: None,
            role: Some(crate::roles::Role::Mbc),
            review: false,
        },
        json!({"type": "hello", "proto": 2, "build": "0.1.0", "min_client_proto": 2,
            "role": "mbc"}),
    );
    round_trip_server(
        ServerMsg::Hello {
            proto: UI_PROTO,
            build: "0.1.0".into(),
            min_client_proto: MIN_CLIENT_PROTO,
            policy: None,
            role: Some(crate::roles::Role::Engineer),
            review: true,
        },
        json!({"type": "hello", "proto": 2, "build": "0.1.0", "min_client_proto": 2,
            "role": "engineer", "review": true}),
    );
    round_trip_server(
        ServerMsg::Result {
            id: "c1".into(),
            data: vec![json!({"ok": true, "data": "Hand1 #"})],
        },
        json!({"type": "result", "id": "c1", "data": [{"ok": true, "data": "Hand1 #"}]}),
    );
    round_trip_server(
        ServerMsg::Subbed {
            sub: "k".into(),
            value: Some(json!(0.85)),
            display: Some("0.0 dB".into()),
            error: None,
        },
        json!({"type": "subbed", "sub": "k", "value": 0.85, "display": "0.0 dB"}),
    );
    round_trip_server(
        ServerMsg::Subbed {
            sub: "k".into(),
            value: None,
            display: None,
            error: None,
        },
        json!({"type": "subbed", "sub": "k"}),
    );
    round_trip_server(
        ServerMsg::Values {
            items: vec![
                ValueItem::value("a", json!(true), None),
                ValueItem::error("b", "not found: tracks[name=X]"),
            ],
        },
        json!({"type": "values", "items": [{"sub": "a", "value": true},
                                            {"sub": "b", "error": "not found: tracks[name=X]"}]}),
    );
    round_trip_server(
        ServerMsg::Instance {
            name: "band".into(),
            online: true,
            busy: false,
            set_name: "Test Site".into(),
            linked: false,
            script_missing: false,
            smixer: false,
            not_playing: None,
            layout: None,
        },
        json!({"type": "instance", "name": "band", "online": true, "busy": false, "set_name": "Test Site"}),
    );
    round_trip_server(
        ServerMsg::Instance {
            name: "mbc".into(),
            online: true,
            busy: false,
            set_name: "MBC".into(),
            linked: true,
            script_missing: false,
            smixer: false,
            not_playing: None,
            layout: None,
        },
        json!({"type": "instance", "name": "mbc", "online": true, "busy": false, "set_name": "MBC",
               "linked": true}),
    );
    // #184 PR D: Live runs without its script.
    round_trip_server(
        ServerMsg::Instance {
            name: "mbc".into(),
            online: false,
            busy: false,
            set_name: String::new(),
            linked: false,
            script_missing: true,
            smixer: false,
            not_playing: None,
            layout: None,
        },
        json!({"type": "instance", "name": "mbc", "online": false, "busy": false, "set_name": "",
               "script_missing": true}),
    );
    // #314: smixer in the MBC Live's place.
    round_trip_server(
        ServerMsg::Instance {
            name: "mbc".into(),
            online: true,
            busy: false,
            set_name: "MBC".into(),
            linked: false,
            script_missing: false,
            smixer: true,
            not_playing: None,
            layout: None,
        },
        json!({"type": "instance", "name": "mbc", "online": true, "busy": false, "set_name": "MBC",
               "smixer": true}),
    );
    // #385: a mixer that is there and does not play says why.
    round_trip_server(
        ServerMsg::Instance {
            name: "master".into(),
            online: false,
            busy: false,
            set_name: String::new(),
            linked: true,
            script_missing: false,
            smixer: true,
            not_playing: Some("no sound card".into()),
            layout: None,
        },
        json!({"type": "instance", "name": "master", "online": false, "busy": false, "set_name": "",
               "linked": true, "smixer": true, "not_playing": "no sound card"}),
    );
    round_trip_server(
        ServerMsg::Hub {
            key: HUB_STAGE_AUT.into(),
            value: json!(false),
        },
        json!({"type": "hub", "key": "stage_aut", "value": false}),
    );
    round_trip_server(
        ServerMsg::Layout { rev: 3 },
        json!({"type": "layout", "rev": 3}),
    );
    round_trip_server(
        ServerMsg::Pong {
            n: 7,
            t: 1_790_000_000_000.25,
            h: 1_790_000_000_004.0,
        },
        json!({"type": "pong", "n": 7, "t": 1_790_000_000_000.25, "h": 1_790_000_000_004.0}),
    );
    round_trip_server(
        ServerMsg::Ack {
            items: vec![
                AckItem::applied("band|live_set tracks 0 mixer_device volume|value", 41, None),
                AckItem::failed("band|live_set|tempo", 9, "instance offline"),
                AckItem::superseded("master|live_set tracks 1 mute|value", 2),
            ],
        },
        json!({"type": "ack", "items": [
            {"key": "band|live_set tracks 0 mixer_device volume|value", "seq": 41},
            {"key": "band|live_set|tempo", "seq": 9, "error": "instance offline"},
            {"key": "master|live_set tracks 1 mute|value", "seq": 2, "superseded": true}]}),
    );
    round_trip_server(
        ServerMsg::Link {
            instance: "band".into(),
            tick_age_ms: 412.5,
            busy: true,
        },
        json!({"type": "link", "instance": "band", "tick_age_ms": 412.5, "busy": true}),
    );
    round_trip_server(
        ServerMsg::Error {
            id: Some("c1".into()),
            message: "instance offline".into(),
        },
        json!({"type": "error", "id": "c1", "message": "instance offline"}),
    );
    round_trip_server(
        ServerMsg::Error {
            id: None,
            message: "unreadable".into(),
        },
        json!({"type": "error", "message": "unreadable"}),
    );
}

#[test]
fn a_null_value_is_a_value_not_a_missing_one() {
    let wire = json!({"type": "values", "items": [{"sub": "g", "value": null}]});
    let msg: ServerMsg = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(
        msg,
        ServerMsg::Values {
            items: vec![ValueItem::value("g", Value::Null, None)]
        }
    );
    assert_eq!(serde_json::to_value(&msg).unwrap(), wire);
    let subbed: ServerMsg =
        serde_json::from_value(json!({"type": "subbed", "sub": "g", "value": null})).unwrap();
    assert!(matches!(
        subbed,
        ServerMsg::Subbed {
            value: Some(Value::Null),
            ..
        }
    ));
}

#[test]
fn hub_key_collapses_whitespace_between_steps() {
    assert_eq!(
        hub_key(
            "band",
            "live_set   tracks 0  mixer_device volume",
            "value",
            true
        ),
        "band|live_set tracks 0 mixer_device volume|value|true"
    );
    assert_eq!(
        hub_key(
            "master",
            " live_set  tracks[name=Hand1 #] mute",
            "value",
            false
        ),
        "master|live_set tracks[name=Hand1 #] mute|value|false"
    );
    assert_ne!(
        hub_key("band", "live_set tracks 0", "mute", false),
        hub_key("band", "live_set tracks 0", "mute", true)
    );
}

#[test]
fn set_keys_are_hub_keys_without_display() {
    assert_eq!(
        set_key("band", "live_set   tracks 0  mixer_device volume", "value"),
        "band|live_set tracks 0 mixer_device volume|value"
    );
    assert_eq!(
        set_key("master", " live_set tracks[name=Hand1 #] mute", "value"),
        "master|live_set tracks[name=Hand1 #] mute|value"
    );
    assert_ne!(
        set_key("band", "live_set tracks 0", "mute"),
        set_key("band", "live_set tracks 0", "solo")
    );
}

#[test]
fn a_hub_keys_write_key_drops_its_display_flag() {
    for display in [true, false] {
        let key = hub_key(
            "band",
            "live_set  tracks[name=Hand1 #] mixer_device volume",
            "value",
            display,
        );
        assert_eq!(
            write_key_of(&key),
            set_key(
                "band",
                "live_set tracks[name=Hand1 #] mixer_device volume",
                "value"
            )
        );
    }
    assert_eq!(
        write_key_of("band|live_set tracks 0|mute|false"),
        "band|live_set tracks 0|mute"
    );
    assert_eq!(write_key_of("no-bar"), "no-bar");
}

#[test]
fn the_hellos_page_policy_is_optional_both_ways() {
    // #90: a hub before the page policy's revision says hello without it,
    // and a page reads that as no policy (no reload on it).
    let older: ServerMsg = serde_json::from_value(
        json!({"type": "hello", "proto": 2, "build": "1.0.8", "min_client_proto": 2}),
    )
    .unwrap();
    assert_eq!(
        older,
        ServerMsg::Hello {
            proto: 2,
            build: "1.0.8".into(),
            min_client_proto: 2,
            policy: None,
            role: None,
            review: false,
        }
    );
    // A field the page does not know is ignored, as a page before #90
    // ignores `policy` (`ServerMsg` denies no unknown field).
    let newer: ServerMsg = serde_json::from_value(json!({"type": "hello", "proto": 2,
        "build": "1.0.9", "min_client_proto": 2, "policy": "p", "later": [1]}))
    .unwrap();
    assert!(matches!(newer, ServerMsg::Hello { policy: Some(p), .. } if p == "p"));
    assert_eq!(POLICY_META, "fohmixer-policy");
}

#[test]
fn the_served_protocol_range() {
    // Protocol 2 only (#43): a protocol 1 page reloads.
    assert_eq!((UI_PROTO, MIN_CLIENT_PROTO), (2, 2));
    assert!(proto_ok(2));
    assert!(!proto_ok(1));
    assert!(!proto_ok(3));
}

#[test]
fn an_instance_names_the_layout_its_places_are_in_and_a_page_what_it_shows() {
    // #329. Without one (an older hub, none served) the key is left out.
    let state = |layout| ServerMsg::Instance {
        name: "mbc".into(),
        online: true,
        busy: false,
        set_name: "set".into(),
        linked: false,
        script_missing: false,
        smixer: false,
        not_playing: None,
        layout,
    };
    let wire = serde_json::to_value(state(Some(7))).unwrap();
    assert_eq!(wire["layout"], 7);
    assert_eq!(
        serde_json::from_value::<ServerMsg>(wire).unwrap(),
        state(Some(7))
    );
    let wire = serde_json::to_value(state(None)).unwrap();
    assert_eq!(wire.get("layout"), None);
    assert_eq!(
        serde_json::from_value::<ServerMsg>(wire).unwrap(),
        state(None)
    );
    round_trip_client(
        ClientMsg::Shows { rev: 7 },
        json!({"type": "shows", "rev": 7}),
    );
}

#[test]
fn deck_messages_round_trip() {
    round_trip_client(
        ClientMsg::DeckView { on: true },
        json!({"type": "deck_view", "on": true}),
    );
    // A down has no hold and no why: neither is on the wire.
    round_trip_client(
        ClientMsg::DeckPress {
            key: 3,
            down: true,
            seq: 7,
            t: 1_790_000_000_123.5,
            hold_ms: None,
            why: None,
        },
        json!({"type": "deck_press", "key": 3, "down": true, "seq": 7, "t": 1_790_000_000_123.5}),
    );
    round_trip_client(
        ClientMsg::DeckPress {
            key: 3,
            down: false,
            seq: 8,
            t: 1_790_000_000_323.5,
            hold_ms: Some(200.0),
            why: Some("cancel".into()),
        },
        json!({"type": "deck_press", "key": 3, "down": false, "seq": 8,
               "t": 1_790_000_000_323.5, "hold_ms": 200.0, "why": "cancel"}),
    );
    round_trip_server(
        ServerMsg::Deck {
            online: false,
            columns: 8,
            rows: 4,
            title: "Stream Deck".into(),
        },
        json!({"type": "deck", "online": false, "columns": 8, "rows": 4, "title": "Stream Deck"}),
    );
    round_trip_server(
        ServerMsg::DeckKeys {
            items: vec![
                DeckKey {
                    key: 0,
                    img: Some("data:image/webp;base64,UklGRg+/=".into()),
                    color: Some("#00aa00".into()),
                    pressed: true,
                },
                DeckKey {
                    key: 31,
                    img: None,
                    color: None,
                    pressed: false,
                },
            ],
        },
        json!({"type": "deck_keys", "items": [
            {"key": 0, "img": "data:image/webp;base64,UklGRg+/=", "color": "#00aa00", "pressed": true},
            {"key": 31, "pressed": false}]}),
    );
    round_trip_server(
        ServerMsg::DeckAck {
            seq: 7,
            ok: true,
            error: None,
            rtt_ms: Some(3.5),
        },
        json!({"type": "deck_ack", "seq": 7, "ok": true, "rtt_ms": 3.5}),
    );
    round_trip_server(
        ServerMsg::DeckAck {
            seq: 9,
            ok: false,
            error: Some("offline".into()),
            rtt_ms: None,
        },
        json!({"type": "deck_ack", "seq": 9, "ok": false, "error": "offline"}),
    );
}

#[test]
fn presenters_messages_round_trip_and_a_switch_is_whole_or_refused() {
    let layout = |code: &str, name: &str| StageLayout {
        code: code.into(),
        name: name.into(),
        description: format!("{name} shown"),
    };
    round_trip_server(
        ServerMsg::Presenter {
            online: Some(true),
            layouts: vec![layout("worship", "WORSHIP"), layout("timer", "TIMER")],
            current: Some("timer".into()),
        },
        json!({"type": "presenter", "online": true, "current": "timer", "layouts": [
            {"code": "worship", "name": "WORSHIP", "description": "WORSHIP shown"},
            {"code": "timer", "name": "TIMER", "description": "TIMER shown"}]}),
    );
    round_trip_server(
        ServerMsg::Presenter {
            online: None,
            layouts: vec![],
            current: None,
        },
        json!({"type": "presenter", "online": null, "layouts": [], "current": null}),
    );
    // Presenter's own list may leave a description out.
    let bare = json!({"code": "api", "name": "API"});
    assert_eq!(
        serde_json::from_value::<StageLayout>(bare).unwrap(),
        StageLayout {
            code: "api".into(),
            name: "API".into(),
            description: String::new(),
        }
    );
    round_trip_server(
        ServerMsg::PresenterAck {
            seq: 4,
            code: "timer".into(),
            ok: true,
            error: None,
        },
        json!({"type": "presenter_ack", "seq": 4, "code": "timer", "ok": true}),
    );
    round_trip_server(
        ServerMsg::PresenterAck {
            seq: 5,
            code: "nope".into(),
            ok: false,
            error: Some("Presenter does not list nope".into()),
        },
        json!({"type": "presenter_ack", "seq": 5, "code": "nope", "ok": false,
               "error": "Presenter does not list nope"}),
    );
    round_trip_client(
        ClientMsg::PresenterSwitch {
            code: "preach".into(),
            seq: 3,
        },
        json!({"type": "presenter_switch", "code": "preach", "seq": 3}),
    );
    // A switch never guesses its layout.
    let no_code = json!({"type": "presenter_switch", "seq": 3});
    assert!(serde_json::from_value::<ClientMsg>(no_code).is_err());
}

#[test]
fn iemmixers_message_round_trips_and_is_whole_or_refused() {
    round_trip_server(
        ServerMsg::Iem {
            url: "https://iem.example.org/".into(),
            title: "IEM MIXER".into(),
        },
        json!({"type": "iem", "url": "https://iem.example.org/", "title": "IEM MIXER"}),
    );
    // The page never guesses a frame's address.
    let no_url = json!({"type": "iem", "title": "IEM MIXER"});
    assert!(serde_json::from_value::<ServerMsg>(no_url).is_err());
}

#[test]
fn ablesets_message_round_trips_and_a_message_this_page_does_not_know_is_ignored() {
    round_trip_server(
        ServerMsg::Ableset {
            title: "AbleSet".into(),
            name: "ableset.example.org".into(),
            parent: "foh.example.org".into(),
            online: Some(true),
            lan_port: 80,
            lan: true,
        },
        json!({"type": "ableset", "title": "AbleSet", "name": "ableset.example.org",
               "parent": "foh.example.org", "online": true, "lan_port": 80, "lan": true}),
    );
    // Not known yet (#90 B3 review 4): before the hub's first read; a page
    // that came through the tunnel (#90 PR C review M2).
    round_trip_server(
        ServerMsg::Ableset {
            title: "AbleSet".into(),
            name: "ableset.example.org".into(),
            parent: "foh.example.org".into(),
            online: None,
            lan_port: 3000,
            lan: false,
        },
        json!({"type": "ableset", "title": "AbleSet", "name": "ableset.example.org",
               "parent": "foh.example.org", "online": null, "lan_port": 3000, "lan": false}),
    );
    // An older hub's message names no `lan`: the tunnel's, as before.
    let older = json!({"type": "ableset", "title": "AbleSet", "name": "ableset.example.org",
                       "parent": "foh.example.org", "online": true, "lan_port": 80});
    assert_eq!(
        serde_json::from_value::<ServerMsg>(older).unwrap(),
        ServerMsg::Ableset {
            title: "AbleSet".into(),
            name: "ableset.example.org".into(),
            parent: "foh.example.org".into(),
            online: Some(true),
            lan_port: 80,
            lan: false,
        }
    );
    // A newer hub's message (#90 B3): any type this page does not know,
    // with any fields, reads as `Unknown` (the page ignores it), never as
    // an error; a known type still has to be whole.
    for newer in [
        json!({"type": "lyrics_page", "stage": {"rows": 2}, "online": true}),
        json!({"type": "a_later_message"}),
    ] {
        let read = serde_json::from_value::<ServerMsg>(newer.clone());
        assert_eq!(read.unwrap(), ServerMsg::Unknown, "{newer}");
    }
    let broken = json!({"type": "ableset", "title": "AbleSet"});
    assert!(serde_json::from_value::<ServerMsg>(broken).is_err());
}

#[test]
fn api_bodies_round_trip() {
    let status = HubStatus {
        instances: vec![InstanceStatus {
            name: "band".into(),
            port: 39101,
            online: true,
            busy: false,
            set_name: "Test Site".into(),
            live_version: "12.2.5".into(),
            script_version: "0.1.0".into(),
            main_tick_age_ms: Some(4.5),
            subscriptions: 2,
            listeners: 4,
            connect_failures: 0,
            last_error: None,
            unfolded: vec!["Stems grp#".into()],
            playing: Some(true),
            script_missing: true,
            smixer: false,
        }],
        layout: LayoutStatus {
            rev: 1,
            error: None,
            unresolved: vec![Unresolved {
                instance: "band".into(),
                target: "live_set tracks[name=Nobody #]".into(),
                error: "not found: tracks[name=Nobody #]".into(),
            }],
            markers: MarkersStatus {
                found: 2,
                problems: vec![crate::markers::MarkerReport {
                    instance: "band".into(),
                    kind: crate::markers::TrackKind::Track,
                    index: 4,
                    name: r#""Vox" +G:x"#.into(),
                    problems: vec![crate::markers::TagProblem::BadGroup { tag: "+G:x".into() }],
                }],
                links: vec![crate::markers::LinkReport {
                    instance: "band".into(),
                    id: "PODKLADY".into(),
                    leader: crate::markers::Leader::Frame,
                    partners: 5,
                }],
                ctrls: vec![crate::markers::CtrlReport {
                    instance: "band".into(),
                    id: crate::layout::CtrlId::Stage,
                    tuners: 1,
                }],
            },
        },
        stage_aut: StageAutStatus {
            on: true,
            writes: 3,
        },
        clients: 1,
        remote: RemoteStatus {
            name: Some("foh.example.org".into()),
            https: Some(HttpsStatus {
                port: 443,
                bound: true,
                bind_error: None,
                cert: CertStatus {
                    serving: true,
                    not_after: Some(1_800_000_000),
                    days_left: Some(60),
                    error: Some("no Cloudflare API token".into()),
                },
            }),
            access: true,
            tunnel: Some(TunnelStatus {
                ready_connections: 4,
                error: None,
                checked: Some(1_790_000_100),
            }),
        },
        client_reports: vec![ClientReport {
            at: 1_790_000_200,
            peer: "127.0.0.1".into(),
            client: Some("203.0.113.7".into()),
            source: "internet".into(),
            fields: ReportFields {
                kind: Some("load".into()),
                display: Some("standalone".into()),
                ua: Some("Mozilla/5.0 (iPad)".into()),
                build: Some("0.1.0".into()),
                host: Some("foh.example.org".into()),
                screen: Some("1194x834@2".into()),
                sw: Some("registered".into()),
                wake_lock: Some("held".into()),
                visibility: Some("visible".into()),
                reconnects: Some("0".into()),
                error: None,
                fps: None,
                long_frame_ms: None,
                touches_max: None,
                pointer: None,
            },
        }],
        companion: Some(CompanionStatus {
            online: true,
            last_error: None,
            connect_failures: 0,
            companion_version: Some("5.0.7+9763-stable-cec2f88e6f".into()),
            api_version: Some("1.12.0".into()),
            keys: 32,
        }),
        ableset: Some(AbleSetStatus {
            name: "ableset.example.org".into(),
            upstream: "http://127.0.0.1:80".into(),
            online: Some(false),
            last_error: Some("AbleSet answers 503".into()),
            checked: Some(1_790_000_100),
            cert: CertStatus {
                serving: true,
                not_after: Some(1_800_000_000),
                days_left: Some(89),
                error: None,
            },
            sockets: 2,
        }),
        sites: vec![SiteStatus {
            name: "mixer.example.org".into(),
            upstream: "http://127.0.0.1:8490".into(),
            cert: CertStatus::default(),
            sockets: 2,
        }],
        presenter: Some(PresenterStatus {
            url: "http://10.0.0.9:8080".into(),
            online: Some(true),
            last_error: None,
            layouts: 9,
            current: Some("worship".into()),
            sockets: 1,
        }),
        reverb: ReverbStatus::default(),
        fader_links: Vec::new(),
        autotune: AutotuneStatus {
            aut: true,
            writes: 3,
            taps: 1,
            targets: vec![
                AutotuneTargetStatus {
                    instance: "band".into(),
                    track: "live_set tracks 6".into(),
                    label: "Vox 2".into(),
                    on: 0,
                    state: TargetState::On,
                    path: Some("live_set tracks 6 devices 0 parameters 1".into()),
                    problem: None,
                    key: Some(KeyTargetStatus {
                        device: Some("gridder".into()),
                        path: Some("live_set tracks 6 devices 0 chains 0 devices 0".into()),
                        values: Some([0.5, 1.0 / 28.0]),
                        shows: Some("F#m".into()),
                        problem: None,
                        want: Some("F#m".into()),
                        state: Some(KeyState::Confirmed),
                    }),
                    decision: Some(Decision {
                        on: true,
                        why: SwitchWhy::Play,
                    }),
                    writing: true,
                },
                AutotuneTargetStatus {
                    instance: "band".into(),
                    track: "live_set tracks 8".into(),
                    label: "#9".into(),
                    on: 127,
                    state: TargetState::Missing,
                    path: None,
                    problem: Some("no rack named Latencies".into()),
                    key: None,
                    decision: None,
                    writing: false,
                },
            ],
            keys: vec![KeyInForce {
                instance: "band".into(),
                song: Some(31),
                key: Some("G".into()),
                time: Some(22897.5),
                playing: Some(true),
                tempo: Some(95.0),
                bar: Some("G".into()),
            }],
            safe: vec![
                SafeStatus {
                    instance: "band".into(),
                    state: SafeState::Kept,
                    targets: 12,
                    problem: None,
                },
                SafeStatus {
                    instance: "master".into(),
                    state: SafeState::Failed,
                    targets: 1,
                    problem: Some("no such function: safe_writes".into()),
                },
            ],
            singers_off: vec!["VOX2".into()],
            engage_delay_ms: 1000,
        },
        songmap: vec![SongMapStatus {
            instance: "band".into(),
            songs: 166,
            keyed: 165,
            changes: 8,
            problems: 0,
            sections: crate::songmap::SectionsState::FirstOf(2),
            at_ms: 1_790_000_300,
            stale: true,
            gave_up: true,
        }],
        lufs: LufsStatus {
            listener: LufsListenerStatus {
                addr: Some("127.0.0.1:39110".into()),
                error: None,
                taken: 40,
                refused: std::collections::BTreeMap::from([("tags".to_string(), 2)]),
                dropped: 1,
                full: 0,
                polled: 25,
                poll_failed: 1,
                polling: 2,
                poll_from: Some("127.0.0.1:51234".into()),
                swept: 9_998,
                sweep_failed: 2,
            },
            devices: vec![LufsDeviceStatus {
                kind: "lufs".into(),
                device: 7,
                version: "v1.19.0".into(),
                parents: vec![
                    "LUFS IN".into(),
                    "CORE Effects".into(),
                    "Vox 1".into(),
                    "FOH Band".into(),
                ],
                state: "matched".into(),
                instance: Some("band".into()),
                age_ms: 40,
                first: -300,
                second: -253,
            }],
            strips: vec![LufsStripStatus {
                instance: "band".into(),
                target: "live_set tracks 1".into(),
                label: "Vox 1".into(),
                track: Some("Vox 1".into()),
                state: crate::lufs::LufsState::In,
                tenths: Some(-253),
                problem: None,
            }],
            history: LufsHistoryStatus {
                points: 3,
                dropped: 1,
            },
            trims: vec![crate::trim::TrimItem {
                instance: "band".into(),
                target: "live_set tracks 3".into(),
                label: "Vox 1".into(),
                goal: -25,
                level: Some(-293),
                off: Some(4),
                hint: Some(4),
                minutes: 23,
                first: Some(1_790_000_000_000),
                trims: vec![crate::trim::TrimDevice {
                    name: "Trim IN 1".into(),
                    tenths: Some(-40),
                    was: Some(0),
                    unsaved: None,
                }],
                changed: Some(1_790_000_100_000),
                input: Some("6".into()),
            }],
        },
        sectors: SectorsStatus {
            rev: 3,
            layouts: 2,
            strips: 5,
            unknown: 1,
            error: None,
        },
        colors: ColorsStatus {
            strips: 4,
            unknown: 1,
            error: None,
        },
        mute_alarms: MuteAlarmsStatus {
            strips: 2,
            unknown: 0,
            error: None,
        },
        mute_guards: MuteGuardsStatus {
            strips: 3,
            unknown: 1,
            error: None,
        },
        scenes: ScenesStatus {
            on: true,
            strips: 2,
            unknown: 0,
            error: None,
            known: 3,
            last: Some("intro".into()),
            glides: 1,
            writes: 40,
        },
        link: Some(LinkStatus {
            listen: "10.0.0.5:39201".into(),
            instance: "mbc".into(),
            peer: Some("10.0.0.6:50000".into()),
            connected_since_ms: Some(1_700_000_000_000),
            links: 2,
            refusals: 1,
            last_refusal: Some("the token expired".into()),
            lufs_dropped: 0,
            error: None,
        }),
        listen: crate::listen::ListenStatus {
            addr: Some("127.0.0.1:39111".into()),
            error: None,
            devices: vec![crate::listen::ListenDeviceStatus {
                device: 9,
                version: "v1.50.0".into(),
                track: "Vox 1".into(),
                set: "FOH Band".into(),
                sample_rate: 48_000,
                sending: true,
                port: 40_007,
                age_ms: 120,
            }],
            target: Some(crate::listen::ListenTargetStatus {
                instance: "band".into(),
                set: "FOH Band".into(),
                track: "Vox 1".into(),
                listeners: 2,
                device: Some(9),
                problem: None,
            }),
            review: None,
            connections: 1,
            frames: 50,
            packets: 50,
            polls: 12,
            frame_polls: 150,
            poll_failed: 1,
            swept: 10_000,
            sweep_failed: 2,
            poll_from: Some("127.0.0.1:51000".into()),
            shared_ports: 1,
            refused: [("not_selected".to_string(), 4)].into(),
        },
        claps: crate::claps::ClapsStatus {
            track: Some("band CLAPS".into()),
            state: crate::claps::ClapsPhase::Clip,
            words: crate::claps::ClapsWords {
                pattern: [false, true, false, true],
                on: true,
                silent: true,
                notes: vec![50],
            },
            device: Some(crate::claps::ClapsDevice {
                version: "v1.52.0".into(),
                running: true,
                age_ms: 300,
            }),
            taps: 7,
            refused: 1,
            clips: 272,
            active_clips: 38,
            clips_error: None,
            signature: Some("4/4".into()),
            sent: 120,
            polls: 9,
        },
        review: Some(crate::review::ReviewStatus {
            recording: true,
            why: None,
            file: Some("song-2026-12-27-101500123".into()),
            song: Some("012 First Song".into()),
            seconds: 61,
            gaps: crate::review::ReviewGaps {
                lead_ms: 320,
                holes: 1,
                hole_ms: 1000,
                dropped: 50,
            },
            files: 3,
            used_bytes: 3_000_000,
            free_bytes: Some(200_000_000_000),
            error: None,
        }),
        silent_start: Some(SilentStartStatus {
            instance: "band".into(),
            waits: Some("plays".into()),
        }),
        follow: Some(FollowStatus {
            url: "https://desk.example.org/last".into(),
            scene: Some("stream mix smixer".into()),
            error: None,
        }),
        lock: Some(crate::lock::LockView {
            sets: Vec::new(),
            error: Some("no answer".into()),
        }),
        hall: Some(HallState::default()),
        voice: Some(crate::voice::VoiceState::default()),
        happening: Some(crate::happening::HappeningStatus {
            token: true,
            readers: 1,
            missing: vec!["band PA BAND".into()],
            last: crate::happening::Happening {
                kind: crate::happening::HappeningKind::Speech,
                since_ms: 1_000,
                at_ms: 2_000,
                speech: Vec::new(),
                music: Vec::new(),
                band: Default::default(),
                scene: None,
            },
        }),
        takes: Some(crate::takes::TakesStatus {
            instance: "band".into(),
            phase: crate::takes::TakesPhase::Recording,
            song: Some("001 Song".into()),
            why: None,
            tracks: vec![crate::takes::TakeTrack {
                helper: "Vox 1 REC take".into(),
                vocal: "Vox 1".into(),
                slot: Some(3),
                recording: true,
                problem: None,
            }],
            spare: Vec::new(),
        }),
        stream_proof: StreamProofStatus {
            automation: false,
            read_only: true,
        },
        login: LoginStatus {
            pins: vec!["mbc".into()],
            error: Some("no engineer PIN".into()),
        },
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["link"]["listen"], "10.0.0.5:39201");
    // #314: the stream's source the hub follows.
    assert_eq!(
        json["follow"],
        json!({"url": "https://desk.example.org/last", "scene": "stream mix smixer", "error": null})
    );
    // #274: which tokens the stream proof takes, the defaults for an older hub.
    assert_eq!(
        json["stream_proof"],
        json!({"automation": false, "read_only": true})
    );
    let mut no_tokens = json.clone();
    no_tokens.as_object_mut().unwrap().remove("stream_proof");
    assert_eq!(
        serde_json::from_value::<HubStatus>(no_tokens)
            .unwrap()
            .stream_proof,
        StreamProofStatus::default()
    );
    // #321: who can log in, the defaults for an older hub.
    assert_eq!(
        json["login"],
        json!({"pins": ["mbc"], "error": "no engineer PIN"})
    );
    let mut no_login = json.clone();
    no_login.as_object_mut().unwrap().remove("login");
    assert_eq!(
        serde_json::from_value::<HubStatus>(no_login).unwrap().login,
        LoginStatus::default()
    );
    // #373: the silent start that is owed, none for an older hub.
    assert_eq!(
        json["silent_start"],
        json!({"instance": "band", "waits": "plays"})
    );
    let mut none_owed = json.clone();
    none_owed.as_object_mut().unwrap().remove("silent_start");
    assert_eq!(
        serde_json::from_value::<HubStatus>(none_owed)
            .unwrap()
            .silent_start,
        None
    );
    // #220: claps, the defaults for an older hub.
    assert_eq!(json["claps"]["state"], "clip");
    assert_eq!(
        json["claps"]["words"]["pattern"],
        json!([false, true, false, true])
    );
    assert_eq!(json["claps"]["device"]["version"], "v1.52.0");
    assert_eq!(json["claps"]["polls"], 9);
    let mut no_polls = json.clone();
    no_polls["claps"].as_object_mut().unwrap().remove("polls");
    assert_eq!(
        serde_json::from_value::<HubStatus>(no_polls)
            .unwrap()
            .claps
            .polls,
        0,
        "#264: an older hub's claps has no polls"
    );
    let mut no_claps = json.clone();
    no_claps.as_object_mut().unwrap().remove("claps");
    assert_eq!(
        serde_json::from_value::<HubStatus>(no_claps).unwrap().claps,
        crate::claps::ClapsStatus::default()
    );
    // #210: Listen, the defaults for an older hub.
    assert_eq!(json["listen"]["target"]["device"], 9);
    assert_eq!(json["listen"]["devices"][0]["track"], "Vox 1");
    assert_eq!(json["listen"]["refused"]["not_selected"], 4);
    // #264: the hub's polls, and each device's poll port.
    assert_eq!(json["listen"]["polls"], 12);
    assert_eq!(json["listen"]["frame_polls"], 150);
    assert_eq!(json["listen"]["poll_failed"], 1);
    assert_eq!(json["listen"]["swept"], 10_000);
    assert_eq!(json["listen"]["sweep_failed"], 2);
    assert_eq!(json["listen"]["poll_from"], "127.0.0.1:51000");
    assert_eq!(json["listen"]["devices"][0]["port"], 40_007);
    assert_eq!(json["listen"]["shared_ports"], 1);
    let mut older = json.clone();
    older.as_object_mut().unwrap().remove("listen");
    assert_eq!(
        serde_json::from_value::<HubStatus>(older).unwrap().listen,
        crate::listen::ListenStatus::default()
    );
    // #203: the guards beside the alarms, the defaults for an older hub.
    assert_eq!(json["mute_guards"], json!({"strips": 3, "unknown": 1}));
    let mut older_hub = json.clone();
    older_hub.as_object_mut().unwrap().remove("mute_guards");
    assert_eq!(
        serde_json::from_value::<HubStatus>(older_hub)
            .unwrap()
            .mute_guards,
        MuteGuardsStatus::default()
    );
    // #207: the scenes, the defaults for an older hub.
    assert_eq!(
        json["scenes"],
        json!({"on": true, "strips": 2, "unknown": 0, "known": 3, "last": "intro",
               "glides": 1, "writes": 40})
    );
    let mut older_hub = json.clone();
    older_hub.as_object_mut().unwrap().remove("scenes");
    assert_eq!(
        serde_json::from_value::<HubStatus>(older_hub)
            .unwrap()
            .scenes,
        ScenesStatus::default()
    );
    assert_eq!(json["link"]["refusals"], 1);
    let back: HubStatus = serde_json::from_value(json.clone()).unwrap();
    assert_eq!(back.link, status.link);
    // #184 PR D: `script_missing`, false in an older hub's answer.
    assert_eq!(json["instances"][0]["script_missing"], true);
    assert!(back.instances[0].script_missing);
    let mut older = json["instances"][0].clone();
    older.as_object_mut().unwrap().remove("script_missing");
    assert!(
        !serde_json::from_value::<InstanceStatus>(older)
            .unwrap()
            .script_missing
    );
    assert_eq!(SCRIPT_MISSING_AFTER_S, 60);
    assert_eq!(
        json["sectors"],
        json!({"rev": 3, "layouts": 2, "strips": 5, "unknown": 1})
    );
    assert_eq!(
        json["lufs"]["strips"],
        json!([{"instance": "band", "target": "live_set tracks 1", "label": "Vox 1",
                "track": "Vox 1", "state": "in", "tenths": -253, "problem": null}])
    );
    assert_eq!(
        json["autotune"],
        json!({"aut": true, "writes": 3, "taps": 1, "targets": [
            {"instance": "band", "track": "live_set tracks 6", "label": "Vox 2", "on": 0,
             "state": "on", "path": "live_set tracks 6 devices 0 parameters 1",
             "key": {"device": "gridder", "path": "live_set tracks 6 devices 0 chains 0 devices 0",
                     "values": [0.5, 1.0 / 28.0], "shows": "F#m", "problem": null,
                     "want": "F#m", "state": "confirmed"},
             "decision": {"on": true, "why": "play"}, "writing": true},
            {"instance": "band", "track": "live_set tracks 8", "label": "#9", "on": 127,
             "state": "missing", "problem": "no rack named Latencies"}],
            "keys": [{"instance": "band", "song": 31, "key": "G", "time": 22897.5,
                      "playing": true, "tempo": 95.0, "bar": "G"}],
            "safe": [
                {"instance": "band", "state": "kept", "targets": 12, "problem": null},
                {"instance": "master", "state": "failed", "targets": 1,
                 "problem": "no such function: safe_writes"}],
            "singers_off": ["VOX2"], "engage_delay_ms": 1000})
    );
    // A hub before the rule (#140 PR 3b) names no decision, no singer off
    // and no taps.
    let mut before_rule = json["autotune"].clone();
    before_rule.as_object_mut().unwrap().remove("singers_off");
    before_rule.as_object_mut().unwrap().remove("taps");
    before_rule
        .as_object_mut()
        .unwrap()
        .remove("engage_delay_ms");
    before_rule["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("decision");
    before_rule["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("writing");
    let before_rule = serde_json::from_value::<AutotuneStatus>(before_rule).unwrap();
    assert!(before_rule.singers_off.is_empty());
    assert_eq!(before_rule.taps, 0);
    assert_eq!(before_rule.engage_delay_ms, 0, "a hub before #190");
    assert_eq!(before_rule.targets[0].decision, None);
    assert!(
        !before_rule.targets[0].writing,
        "a hub before #140's spread"
    );
    // Every why's name.
    assert_eq!(
        serde_json::to_value([
            SwitchWhy::Aut,
            SwitchWhy::Held,
            SwitchWhy::Unconfirmed,
            SwitchWhy::Stop,
            SwitchWhy::Span,
            SwitchWhy::NoKey,
            SwitchWhy::SingerOff,
            SwitchWhy::Problem,
            SwitchWhy::AnotherWriter,
            SwitchWhy::Unarmed,
            SwitchWhy::Mismatch,
            SwitchWhy::Play,
        ])
        .unwrap(),
        json!([
            "aut",
            "held",
            "unconfirmed",
            "stop",
            "span",
            "no_key",
            "singer_off",
            "problem",
            "another_writer",
            "unarmed",
            "mismatch",
            "play"
        ])
    );
    assert_eq!(
        serde_json::to_value([SafeState::Sent, SafeState::Kept, SafeState::Failed]).unwrap(),
        json!(["sent", "kept", "failed"])
    );
    // A hub before the DRY writes (#140 PR 3a) names no registration.
    let mut before_safe = json["autotune"].clone();
    before_safe.as_object_mut().unwrap().remove("safe");
    assert!(
        serde_json::from_value::<AutotuneStatus>(before_safe)
            .unwrap()
            .safe
            .is_empty()
    );
    // Every key state's name (#140 PR 2b).
    assert_eq!(
        serde_json::to_value([
            KeyState::NoKey,
            KeyState::Writing,
            KeyState::Confirmed,
            KeyState::Mismatch,
            KeyState::Refused,
            KeyState::AnotherWriter
        ])
        .unwrap(),
        json!([
            "no_key",
            "writing",
            "confirmed",
            "mismatch",
            "refused",
            "another_writer"
        ])
    );
    // A hub before the writes (#140 PR 2a) names no want, state or bar.
    let mut before_writes = json["autotune"].clone();
    for field in ["want", "state"] {
        before_writes["targets"][0]["key"]
            .as_object_mut()
            .unwrap()
            .remove(field);
    }
    before_writes["keys"][0]
        .as_object_mut()
        .unwrap()
        .remove("bar");
    let before_writes = serde_json::from_value::<AutotuneStatus>(before_writes).unwrap();
    let key = before_writes.targets[0].key.as_ref().unwrap();
    assert_eq!((&key.want, key.state), (&None, None));
    assert_eq!(before_writes.keys[0].bar, None);
    // A hub before the key path (#140 PR 2) names no key device and no
    // key in force.
    let mut before_keys = json["autotune"].clone();
    before_keys.as_object_mut().unwrap().remove("keys");
    before_keys["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("key");
    let before_keys = serde_json::from_value::<AutotuneStatus>(before_keys).unwrap();
    assert!(before_keys.keys.is_empty());
    assert_eq!(before_keys.targets[0].key, None);
    assert_eq!(
        serde_json::from_value::<KeyTargetStatus>(json!({})).unwrap(),
        KeyTargetStatus::default()
    );
    assert_eq!(
        serde_json::from_value::<KeyInForce>(json!({})).unwrap(),
        KeyInForce::default()
    );
    assert_eq!(
        json["songmap"],
        json!([{"instance": "band", "songs": 166, "keyed": 165, "changes": 8, "problems": 0,
                "sections": {"first_of": 2}, "at_ms": 1_790_000_300_u64, "stale": true,
                "gave_up": true}])
    );
    // A hub before the give-ups (PR #145 review M7) names none.
    let mut before_give_ups = json["songmap"][0].clone();
    before_give_ups.as_object_mut().unwrap().remove("gave_up");
    assert!(
        !serde_json::from_value::<SongMapStatus>(before_give_ups)
            .unwrap()
            .gave_up
    );
    // A hub before the song map (#140) names none.
    let mut older = json.clone();
    older.as_object_mut().unwrap().remove("songmap");
    assert_eq!(
        serde_json::from_value::<HubStatus>(older).unwrap().songmap,
        vec![]
    );
    // The certificate's fields stand beside the port's.
    assert_eq!(
        json["remote"]["https"],
        json!({"port": 443, "bound": true, "bind_error": null, "serving": true,
               "not_after": 1_800_000_000, "days_left": 60, "error": "no Cloudflare API token"})
    );
    assert_eq!(json["remote"]["tunnel"]["ready_connections"], 4);
    assert_eq!(json["remote"]["access"], json!(true));
    assert_eq!(
        json["layout"]["markers"],
        json!({"found": 2, "problems": [{"instance": "band", "kind": "track", "index": 4,
               "name": "\"Vox\" +G:x", "problems": [{"code": "bad_group", "tag": "+G:x"}]}],
               "links": [{"instance": "band", "id": "PODKLADY", "leader": "frame", "partners": 5}],
               "ctrls": [{"instance": "band", "id": "stage", "tuners": 1}]})
    );
    // A hub before the fader links (#130) and the ctrl ids (#104) names none.
    let mut unlinked = json["layout"]["markers"].clone();
    unlinked.as_object_mut().unwrap().remove("links");
    unlinked.as_object_mut().unwrap().remove("ctrls");
    let older = serde_json::from_value::<MarkersStatus>(unlinked).unwrap();
    assert_eq!(older.links, vec![]);
    assert_eq!(older.ctrls, vec![]);
    // A report's fields sit next to when and where it came from.
    assert_eq!(
        json["client_reports"][0],
        json!({"at": 1_790_000_200_u64, "peer": "127.0.0.1", "client": "203.0.113.7",
               "source": "internet",
               "kind": "load", "display": "standalone", "ua": "Mozilla/5.0 (iPad)",
               "build": "0.1.0", "host": "foh.example.org", "screen": "1194x834@2",
               "sw": "registered", "wake_lock": "held", "visibility": "visible",
               "reconnects": "0", "error": null,
               "fps": null, "long_frame_ms": null, "touches_max": null, "pointer": null})
    );
    // An older hub's answer has no `remote` and no `client_reports`: the
    // defaults.
    let mut older = json.clone();
    older.as_object_mut().unwrap().remove("remote");
    older.as_object_mut().unwrap().remove("client_reports");
    older.as_object_mut().unwrap().remove("companion");
    older.as_object_mut().unwrap().remove("ableset");
    older["layout"].as_object_mut().unwrap().remove("markers");
    let older = serde_json::from_value::<HubStatus>(older).unwrap();
    assert_eq!(older.remote, RemoteStatus::default());
    assert_eq!(older.layout.markers, MarkersStatus::default());
    assert!(older.client_reports.is_empty());
    assert_eq!(
        older.companion, None,
        "an older hub's answer has no Stream Deck"
    );
    assert_eq!(older.ableset, None, "nor AbleSet's page");
    let mut before_reverb = json.clone();
    before_reverb.as_object_mut().unwrap().remove("reverb");
    before_reverb.as_object_mut().unwrap().remove("fader_links");
    let before_reverb = serde_json::from_value::<HubStatus>(before_reverb).unwrap();
    assert_eq!(before_reverb.reverb, ReverbStatus::default());
    assert!(before_reverb.fader_links.is_empty());
    // A hub before AUTOTUNE (#104) names none: its defaults.
    let mut before_autotune = json.clone();
    before_autotune.as_object_mut().unwrap().remove("autotune");
    let before_autotune = serde_json::from_value::<HubStatus>(before_autotune).unwrap();
    assert_eq!(before_autotune.autotune, AutotuneStatus::default());
    assert_eq!(
        serde_json::to_value(AutotuneStatus::default()).unwrap(),
        json!({"aut": false, "writes": 0, "taps": 0, "targets": [], "keys": [], "safe": [],
               "engage_delay_ms": 0}),
        "#190: the wait is shown at 0 too"
    );
    assert_eq!(
        serde_json::from_value::<HubStatus>(json.clone())
            .unwrap()
            .autotune,
        status.autotune
    );
    assert_eq!(json["ableset"]["cert"]["days_left"], 89);
    assert_eq!(json["ableset"]["sockets"], 2);
    // A hub before the WebSocket tunnel (#90 B2) names none.
    let mut before = json["ableset"].clone();
    before.as_object_mut().unwrap().remove("sockets");
    let before = serde_json::from_value::<AbleSetStatus>(before).unwrap();
    assert_eq!(before.sockets, 0);
    // The link (#90 B3): a hub before it names none, so it reads as not
    // known.
    assert_eq!(json["ableset"]["upstream"], "http://127.0.0.1:80");
    assert_eq!(json["ableset"]["online"], json!(false));
    assert_eq!(json["ableset"]["last_error"], "AbleSet answers 503");
    assert_eq!(json["ableset"]["checked"], 1_790_000_100_i64);
    let mut unlinked = json["ableset"].clone();
    for field in ["upstream", "online", "last_error", "checked"] {
        unlinked.as_object_mut().unwrap().remove(field);
    }
    let unlinked = serde_json::from_value::<AbleSetStatus>(unlinked).unwrap();
    assert_eq!(
        (
            unlinked.upstream.as_str(),
            unlinked.online,
            unlinked.last_error,
            unlinked.checked
        ),
        ("", None, None, None)
    );
    assert_eq!(json["companion"]["keys"], 32);
    assert_eq!(json["companion"]["api_version"], "1.12.0");
    assert_eq!(json["instances"][0]["listeners"], 4);
    assert_eq!(json["stage_aut"]["writes"], 3);
    // REVERB and the fader links' switches (#130): the defaults here, and
    // the defaults from an older hub.
    assert_eq!(
        json["reverb"],
        json!({"aut": false, "faders": 0, "writes": 0, "hands": 0})
    );
    assert_eq!(json["fader_links"], json!([]));
    assert_eq!(json["instances"][0]["connect_failures"], 0);
    assert_eq!(
        json["layout"]["unresolved"][0],
        json!({"instance": "band", "target": "live_set tracks[name=Nobody #]",
               "error": "not found: tracks[name=Nobody #]"})
    );
    assert_eq!(serde_json::from_value::<HubStatus>(json).unwrap(), status);
    assert_eq!(
        serde_json::to_value(ApiError::new("ROLE", "Not allowed")).unwrap(),
        json!({"code": "ROLE", "message": "Not allowed"})
    );
}

#[test]
fn a_report_body_keeps_its_known_fields_only() {
    // Missing fields are none; a field the hub does not know is dropped.
    let body = json!({"kind": "error", "error": "boom", "cookie": "secret", "ua": null});
    assert_eq!(
        serde_json::from_value::<ReportFields>(body).unwrap(),
        ReportFields {
            kind: Some("error".into()),
            display: None,
            ua: None,
            build: None,
            host: None,
            screen: None,
            sw: None,
            wake_lock: None,
            visibility: None,
            reconnects: None,
            error: Some("boom".into()),
            fps: None,
            long_frame_ms: None,
            touches_max: None,
            pointer: None,
        }
    );
    // A perf report's numbers (#5, K4) are fields of their own.
    let perf = json!({"kind": "perf", "fps": "59.9", "long_frame_ms": "34",
                      "touches_max": "4", "pointer": "touch"});
    assert_eq!(
        serde_json::from_value::<ReportFields>(perf).unwrap(),
        ReportFields {
            kind: Some("perf".into()),
            fps: Some("59.9".into()),
            long_frame_ms: Some("34".into()),
            touches_max: Some("4".into()),
            pointer: Some("touch".into()),
            ..ReportFields::default()
        }
    );
    assert_eq!(
        serde_json::from_value::<ReportFields>(json!({})).unwrap(),
        ReportFields::default()
    );
}

#[test]
fn eq_messages_round_trip() {
    use crate::eq::{Crop, EqItem, EqLock, EqState, Part, Touch};
    use crate::layout::{Anchor, Binding};
    let binding = Binding {
        instance: "band".into(),
        anchor: Anchor::Track {
            name: "Hand2 #".into(),
        },
        path: None,
    };
    let binding_wire = json!({"instance": "band", "anchor": {"kind": "track", "name": "Hand2 #"}});
    round_trip_client(
        ClientMsg::EqList {
            binding: binding.clone(),
        },
        json!({"type": "eq_list", "binding": binding_wire.clone()}),
    );
    round_trip_client(
        ClientMsg::EqOpen {
            instance: "band".into(),
            path: "live_set tracks 1 devices 0".into(),
            area: None,
        },
        json!({"type": "eq_open", "instance": "band", "path": "live_set tracks 1 devices 0"}),
    );
    // PR G: the page's picture area (CSS px) with the open, and again when
    // it changes.
    round_trip_client(
        ClientMsg::EqOpen {
            instance: "band".into(),
            path: "live_set tracks 1 devices 0".into(),
            area: Some(crate::eq::Area { w: 390.0, h: 765.5 }),
        },
        json!({"type": "eq_open", "instance": "band", "path": "live_set tracks 1 devices 0",
               "area": {"w": 390.0, "h": 765.5}}),
    );
    round_trip_client(
        ClientMsg::EqArea { w: 844.0, h: 346.0 },
        json!({"type": "eq_area", "w": 844.0, "h": 346.0}),
    );
    round_trip_client(
        ClientMsg::EqInput {
            touch: Touch::Down,
            x: 431.5,
            y: 315.0,
            n: 12,
            seen: Some(11),
        },
        json!({"type": "eq_input", "touch": "down", "x": 431.5, "y": 315.0, "n": 12, "seen": 11}),
    );
    // PR J: a move has no `seen`.
    round_trip_client(
        ClientMsg::EqInput {
            touch: Touch::Move,
            x: 432.0,
            y: 316.0,
            n: 13,
            seen: None,
        },
        json!({"type": "eq_input", "touch": "move", "x": 432.0, "y": 316.0, "n": 13}),
    );
    round_trip_client(ClientMsg::EqClose, json!({"type": "eq_close"}));
    // PR L: the part of the picture the page shows, of the picture's size it
    // drew, or the whole picture.
    round_trip_client(
        ClientMsg::EqView {
            part: Some(Part {
                crop: Crop {
                    x: 320,
                    y: 160,
                    w: 640,
                    h: 400,
                },
                picture: (1349, 809),
            }),
        },
        json!({
            "type": "eq_view",
            "part": {"crop": {"x": 320, "y": 160, "w": 640, "h": 400}, "picture": [1349, 809]}
        }),
    );
    round_trip_client(ClientMsg::EqView { part: None }, json!({"type": "eq_view"}));
    // PR I: the page got a frame of its open editor.
    round_trip_client(
        ClientMsg::EqFrameAck {
            session: 7,
            seq: 12,
        },
        json!({"type": "eq_frame_ack", "session": 7, "seq": 12}),
    );
    // PR P2a: Pro-Q's own undo, numbered with the page's inputs, and its
    // answer to that page.
    round_trip_client(
        ClientMsg::EqUndo { n: 14 },
        json!({"type": "eq_undo", "n": 14}),
    );
    round_trip_server(
        ServerMsg::EqUndo {
            session: 3,
            n: 14,
            result: "done".into(),
        },
        json!({"type": "eq_undo", "session": 3, "n": 14, "result": "done"}),
    );
    round_trip_server(
        ServerMsg::EqUndo {
            session: 0,
            n: 2,
            result: crate::eq::reason::NO_EDITOR.into(),
        },
        json!({"type": "eq_undo", "session": 0, "n": 2, "result": "no such editor"}),
    );
    round_trip_server(
        ServerMsg::EqList {
            binding: binding.clone(),
            items: vec![EqItem {
                path: "live_set tracks 1 devices 1 chains 0 devices 0".into(),
                place: "Vocal FX › Main".into(),
                name: "Pro-Q 4".into(),
                picture: true,
            }],
            error: None,
        },
        json!({"type": "eq_list", "binding": binding_wire.clone(), "items": [
            {"path": "live_set tracks 1 devices 1 chains 0 devices 0", "place": "Vocal FX › Main",
             "name": "Pro-Q 4", "picture": true}]}),
    );
    round_trip_server(
        ServerMsg::EqList {
            binding,
            items: Vec::new(),
            error: Some("instance offline".into()),
        },
        json!({"type": "eq_list", "binding": binding_wire, "items": [], "error": "instance offline"}),
    );
    round_trip_server(
        ServerMsg::EqLocks {
            items: vec![EqLock {
                instance: "band".into(),
                path: "live_set tracks 1 devices 0".into(),
                mine: false,
                since: 1_790_000_000_000.0,
            }],
        },
        json!({"type": "eq_locks", "items": [{"instance": "band", "path": "live_set tracks 1 devices 0",
                                              "mine": false, "since": 1_790_000_000_000.0}]}),
    );
    round_trip_server(
        ServerMsg::Eq {
            instance: "band".into(),
            path: "live_set tracks 1 devices 0".into(),
            state: EqState::Open,
            session: Some(3),
            width: Some(1349),
            height: Some(809),
            reason: None,
            since: None,
        },
        json!({"type": "eq", "instance": "band", "path": "live_set tracks 1 devices 0",
               "state": "open", "session": 3, "width": 1349, "height": 809}),
    );
    // A refusal names why and, for a lock, since when.
    round_trip_server(
        ServerMsg::Eq {
            instance: "band".into(),
            path: "live_set tracks 1 devices 0".into(),
            state: EqState::Closed,
            session: None,
            width: None,
            height: None,
            reason: Some("locked".into()),
            since: Some(1_790_000_000_000.0),
        },
        json!({"type": "eq", "instance": "band", "path": "live_set tracks 1 devices 0",
               "state": "closed", "reason": "locked", "since": 1_790_000_000_000.0}),
    );
}

#[test]
fn idle_messages_round_trip() {
    // #51: an idle page names its meter period; a paused one 0; a woken
    // one none, and nothing of it is on the wire.
    round_trip_client(
        ClientMsg::Idle {
            on: true,
            meter_ms: Some(250),
        },
        json!({"type": "idle", "on": true, "meter_ms": 250}),
    );
    round_trip_client(
        ClientMsg::Idle {
            on: true,
            meter_ms: Some(0),
        },
        json!({"type": "idle", "on": true, "meter_ms": 0}),
    );
    round_trip_client(
        ClientMsg::Idle {
            on: false,
            meter_ms: None,
        },
        json!({"type": "idle", "on": false}),
    );
    // An idle page that names no period reads as none (the default).
    assert_eq!(
        serde_json::from_value::<ClientMsg>(json!({"type": "idle", "on": true})).unwrap(),
        ClientMsg::Idle {
            on: true,
            meter_ms: None
        }
    );
}

#[test]
fn the_meter_props_are_lives_three_meters() {
    assert_eq!(
        METER_PROPS,
        [
            "output_meter_level",
            "output_meter_left",
            "output_meter_right"
        ]
    );
}

#[test]
fn a_meter_key_is_read_from_the_right() {
    for prop in METER_PROPS {
        for display in [false, true] {
            let key = hub_key("band", "live_set tracks[name=Hand1 #]", prop, display);
            assert!(is_meter_key(&key), "{key}");
        }
    }
    for prop in ["mute", "value", "color", "output_meter", "meter_level"] {
        let key = hub_key("band", "live_set tracks[name=Hand1 #]", prop, false);
        assert!(!is_meter_key(&key), "{key}");
    }
    // A `|` inside a track name cannot fool it: read from the left, the
    // first key's third field would be a meter prop, the second's not one.
    assert!(!is_meter_key(
        "band|live_set tracks[name=a|output_meter_level|b]|mute|false"
    ));
    assert!(is_meter_key(
        "band|live_set tracks[name=a|b]|output_meter_left|false"
    ));
    // The display field is not the prop; a key without one has none.
    assert!(!is_meter_key(
        "band|live_set tracks 0|mute|output_meter_level"
    ));
    assert!(!is_meter_key("output_meter_level"));
    assert!(!is_meter_key(""));
}

#[test]
fn the_meter_pace_of_an_idle_message() {
    assert_eq!(
        (IDLE_METER_MS, IDLE_METER_MIN_MS, IDLE_METER_MAX_MS),
        (250, 100, 2000)
    );
    let every = |ms: u64| Pace::Every(Duration::from_millis(ms));
    // Awake: full rate, whatever the period says.
    assert_eq!(meter_pace(false, None), Pace::Full);
    assert_eq!(meter_pace(false, Some(250)), Pace::Full);
    assert_eq!(meter_pace(false, Some(0)), Pace::Full);
    assert_eq!(Pace::default(), Pace::Full);
    // 0 pauses: a hidden page (a locked iPad) gets no meters.
    assert_eq!(meter_pace(true, Some(0)), Pace::Paused);
    // Absent: the default period; any other clamped to 100..=2000.
    assert_eq!(meter_pace(true, None), every(250));
    assert_eq!(meter_pace(true, Some(1)), every(100));
    assert_eq!(meter_pace(true, Some(99)), every(100));
    assert_eq!(meter_pace(true, Some(100)), every(100));
    assert_eq!(meter_pace(true, Some(101)), every(101));
    assert_eq!(meter_pace(true, Some(250)), every(250));
    assert_eq!(meter_pace(true, Some(1999)), every(1999));
    assert_eq!(meter_pace(true, Some(2000)), every(2000));
    assert_eq!(meter_pace(true, Some(2001)), every(2000));
    assert_eq!(meter_pace(true, Some(u32::MAX)), every(2000));
}

#[test]
fn a_linked_mutes_writes_go_as_one_sets_message_of_set_items() {
    // #127: a `set`'s fields, each item its own key, seq and ack.
    let set = |target: &str, seq: u64| ClientMsg::Set {
        instance: "band".into(),
        target: target.into(),
        prop: "mute".into(),
        value: json!(true),
        seq,
        t: 1_790_000_000_123.5,
        is_final: true,
    };
    let items: Vec<SetItem> = [
        set("live_set tracks 3", 7),
        set("live_set return_tracks 1", 8),
    ]
    .into_iter()
    .filter_map(SetItem::of)
    .collect();
    assert_eq!(
        items[1],
        SetItem {
            instance: "band".into(),
            target: "live_set return_tracks 1".into(),
            prop: "mute".into(),
            value: json!(true),
            seq: 8,
            t: 1_790_000_000_123.5,
            is_final: true,
        }
    );
    round_trip_client(
        ClientMsg::Sets { sets: items },
        json!({"type": "sets", "sets": [
            {"instance": "band", "target": "live_set tracks 3", "prop": "mute", "value": true,
             "seq": 7, "t": 1_790_000_000_123.5, "final": true},
            {"instance": "band", "target": "live_set return_tracks 1", "prop": "mute", "value": true,
             "seq": 8, "t": 1_790_000_000_123.5, "final": true}]}),
    );
    // Any other message carries no write.
    assert_eq!(SetItem::of(ClientMsg::Unsub { sub: "k".into() }), None);
}

#[test]
fn the_reverb_state_is_one_message_with_its_faders() {
    let state = ReverbState {
        aut: true,
        low: Some(Low::Stop),
        playing: Some(false),
        waiting: false,
        faders: vec![
            ReverbFader {
                key: "band|live_set tracks 4 mixer_device volume|value".into(),
                label: "Rev ST".into(),
                back: Some(0.85),
                hand: false,
            },
            ReverbFader {
                key: "band|live_set tracks 5 mixer_device volume|value".into(),
                label: "Rev PA".into(),
                back: None,
                hand: true,
            },
        ],
    };
    let wire = json!({"type": "reverb", "aut": true, "low": "stop", "playing": false,
        "faders": [
            {"key": "band|live_set tracks 4 mixer_device volume|value", "label": "Rev ST", "back": 0.85},
            {"key": "band|live_set tracks 5 mixer_device volume|value", "label": "Rev PA", "hand": true}]});
    assert_eq!(
        serde_json::to_value(ServerMsg::Reverb(state.clone())).unwrap(),
        wire
    );
    assert_eq!(
        serde_json::from_value::<ServerMsg>(wire).unwrap(),
        ServerMsg::Reverb(state)
    );
    let bare = json!({"type": "reverb", "aut": false, "faders": []});
    match serde_json::from_value::<ServerMsg>(bare).unwrap() {
        ServerMsg::Reverb(s) => {
            assert!(s.low.is_none() && s.playing.is_none() && !s.waiting && !s.aut)
        }
        other => panic!("{other:?}"),
    }
    let waiting = json!({"type": "reverb", "aut": true, "waiting": true, "faders": []});
    match serde_json::from_value::<ServerMsg>(waiting.clone()).unwrap() {
        ServerMsg::Reverb(s) => {
            assert!(s.waiting);
            assert_eq!(serde_json::to_value(ServerMsg::Reverb(s)).unwrap(), waiting);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(
        (HUB_REVERB_AUT, HUB_REVERB_LOW),
        ("reverb_aut", "reverb_low")
    );
    assert_eq!(serde_json::to_value(Low::Tap).unwrap(), json!("tap"));
}

#[test]
fn a_fader_links_hub_key_names_its_set_and_id_and_reads_back() {
    let link = LinkId {
        instance: "band".into(),
        id: "REV".into(),
    };
    assert_eq!(FADER_LINK_PREFIX, "fader_link|");
    assert_eq!(fader_link_key(&link), "fader_link|band|REV");
    assert_eq!(fader_link_of("fader_link|band|REV"), Some(link));
    for key in [
        "fader_link|band|",
        "fader_link||REV",
        "fader_link|REV",
        "stage_aut",
        "reverb_aut|band|REV",
    ] {
        assert_eq!(fader_link_of(key), None, "{key}");
    }
    let status = FaderLinkStatus {
        instance: "band".into(),
        id: "REV".into(),
        on: true,
    };
    assert_eq!(
        serde_json::to_value(&status).unwrap(),
        json!({"instance": "band", "id": "REV", "on": true})
    );
}

#[test]
fn an_autotune_message_round_trips_and_an_older_page_reads_it_as_unknown() {
    let state = AutotuneState {
        aut: true,
        playing: Some(false),
        targets: vec![
            AutotuneTargetState {
                label: "Vox 2".into(),
                state: TargetState::On,
            },
            AutotuneTargetState {
                label: "#8".into(),
                state: TargetState::Missing,
            },
        ],
        song: None,
        key: None,
        checking: false,
        singers: Vec::new(),
        map_problems: 0,
        map_changes: 0,
        map_keyed: 0,
        bar: None,
        change: None,
        map_texts: Vec::new(),
    };
    let wire = json!({"type": "autotune", "aut": true, "playing": false, "targets": [
        {"label": "Vox 2", "state": "on"}, {"label": "#8", "state": "missing"}]});
    round_trip_server(ServerMsg::Autotune(state), wire);
    // Before the transport is heard: no `playing` key.
    let unheard = AutotuneState {
        aut: false,
        playing: None,
        targets: vec![AutotuneTargetState {
            label: "#8".into(),
            state: TargetState::Waiting,
        }],
        song: None,
        key: None,
        checking: false,
        singers: Vec::new(),
        map_problems: 0,
        map_changes: 0,
        map_keyed: 0,
        bar: None,
        change: None,
        map_texts: Vec::new(),
    };
    round_trip_server(
        ServerMsg::Autotune(unheard),
        json!({"type": "autotune", "aut": false, "targets": [{"label": "#8", "state": "waiting"}]}),
    );
    // #140 PR 3b (spec §9): the song and key in force, the check, the
    // singers, the song map's counts and Live's bar.
    let told = AutotuneState {
        aut: true,
        playing: Some(true),
        targets: Vec::new(),
        song: Some(31),
        key: Some("F".into()),
        checking: true,
        singers: vec![
            SingerState {
                id: "VOX1".into(),
                label: "Vox 1".into(),
                stream: TrackState::Tune,
                pa: TrackState::Dry,
                off: false,
                key_ok: false,
                why: Some("PA: waits for Live's track list".into()),
                confirmed: false,
                waiting: true,
            },
            SingerState {
                id: "#Vox 7".into(),
                label: "Vox 7".into(),
                stream: TrackState::None,
                pa: TrackState::Dry,
                off: true,
                key_ok: true,
                why: None,
                confirmed: true,
                waiting: false,
            },
        ],
        map_problems: 1,
        map_changes: 8,
        map_keyed: 165,
        bar: Some("F".into()),
        change: Some(ComingChange {
            key: "G".into(),
            clip: "Key {G}".into(),
        }),
        map_texts: vec!["song 088: not ended by SONG END, STOP or AUTOSTOP".into()],
    };
    round_trip_server(
        ServerMsg::Autotune(told),
        json!({"type": "autotune", "aut": true, "playing": true, "targets": [],
               "song": 31, "key": "F", "checking": true, "singers": [
                   {"id": "VOX1", "label": "Vox 1", "stream": "tune", "pa": "dry",
                    "off": false, "key_ok": false, "why": "PA: waits for Live's track list",
                    "waiting": true},
                   {"id": "#Vox 7", "label": "Vox 7", "stream": "none", "pa": "dry",
                    "off": true, "key_ok": true, "confirmed": true}],
               "map_problems": 1, "map_changes": 8, "map_keyed": 165, "bar": "F",
               "change": {"key": "G", "clip": "Key {G}"},
               "map_texts": ["song 088: not ended by SONG END, STOP or AUTOSTOP"]}),
    );
    assert_eq!(MAP_TEXTS, 3);
    assert!(is_zero(&0));
    assert!(!is_zero(&1));
    assert_eq!(HUB_AUTOTUNE_SINGER, "autotune_singer");
    assert_eq!(
        serde_json::to_value(TargetState::Off).unwrap(),
        json!("off")
    );
    assert_eq!(
        (HUB_AUTOTUNE_AUT, HUB_AUTOTUNE),
        ("autotune_aut", "autotune")
    );
}

#[test]
fn a_song_map_reports_keys_with_their_names() {
    // #140 review M7: every key of the report carries its name, in spans
    // and in changes; an older hub's answer without names still reads.
    let span = crate::songmap::Span {
        number: 31,
        start: 22766.0,
        end: Some(23501.0),
        key: Some(crate::songmap::Key {
            root: 6,
            minor: true,
        }),
        changes: vec![crate::songmap::KeyChange {
            time: 22897.0,
            key: crate::songmap::Key {
                root: 3,
                minor: false,
            },
        }],
        clips: vec!["Key {Eb}".into()],
        name: "Morning Light".into(),
    };
    let report = SpanReport::from(&span);
    assert_eq!(
        serde_json::to_value(&report).unwrap(),
        json!({"number": 31, "start": 22766.0, "end": 23501.0,
               "key": {"root": 6, "minor": true, "name": "F#m"},
               "changes": [{"time": 22897.0, "key": {"root": 3, "minor": false, "name": "Eb"}}]})
    );
    let keyless = crate::songmap::Span {
        number: 88,
        start: 0.0,
        end: None,
        key: None,
        changes: Vec::new(),
        clips: Vec::new(),
        name: String::new(),
    };
    assert_eq!(
        serde_json::to_value(SpanReport::from(&keyless)).unwrap(),
        json!({"number": 88, "start": 0.0, "end": null, "key": null, "changes": []})
    );
    let older: SpanReport = serde_json::from_value(json!({
        "number": 31, "start": 0.0, "end": 9.0, "key": {"root": 6, "minor": true},
        "changes": [{"time": 1.0, "key": {"root": 3, "minor": false}}]}))
    .unwrap();
    assert_eq!(
        older.key,
        Some(KeyReport {
            root: 6,
            minor: true,
            name: String::new()
        })
    );
    assert_eq!(older.changes[0].key.name, "");
}

#[test]
fn lufs_items_round_trip() {
    round_trip_server(
        ServerMsg::Lufs {
            items: vec![
                LufsItem {
                    instance: "band".into(),
                    target: "live_set tracks 1".into(),
                    tenths: Some(-253),
                    voice: Some(-248),
                    problem: None,
                },
                LufsItem {
                    instance: "master".into(),
                    target: "live_set return_tracks 0".into(),
                    tenths: None,
                    voice: None,
                    problem: Some(LufsProblem::TwoLufsMeters),
                },
            ],
        },
        json!({"type": "lufs", "items": [
            {"instance": "band", "target": "live_set tracks 1", "tenths": -253, "voice": -248},
            {"instance": "master", "target": "live_set return_tracks 0", "tenths": null,
             "problem": "two_lufs_meters"},
        ]}),
    );
}

#[test]
fn an_older_hubs_status_reads_with_no_lufs() {
    let status: LufsStatus = serde_json::from_value(json!({})).unwrap();
    assert_eq!(status, LufsStatus::default());
    let listener: LufsListenerStatus =
        serde_json::from_value(json!({"addr": "127.0.0.1:39110", "taken": 3})).unwrap();
    assert_eq!(listener.addr.as_deref(), Some("127.0.0.1:39110"));
    assert_eq!((listener.taken, listener.dropped), (3, 0));
    assert_eq!(
        (listener.polled, listener.poll_failed, listener.polling),
        (0, 0, 0)
    );
    // #264: the poll socket's address and the start's sweep.
    assert_eq!(listener.poll_from, None);
    assert_eq!((listener.swept, listener.sweep_failed), (0, 0));
}

#[test]
fn sectors_messages_round_trip() {
    let doc: crate::sectors::SectorsDoc =
        serde_json::from_value(json!({"rev": 2, "sectors": {"lu": [
        {"id": "lu-1", "title": "VOX", "strips": [{"instance": "band", "label": "Vox 1"}]}]}}))
        .unwrap();
    round_trip_server(
        ServerMsg::Sectors { doc: doc.clone() },
        json!({"type": "sectors", "doc": {"rev": 2, "sectors": {"lu": [
            {"id": "lu-1", "title": "VOX", "strips": [{"instance": "band", "label": "Vox 1"}]}]}}}),
    );
    // An older hub's `undo` (its ↶, gone since the owner's 29.10.2026) is
    // ignored.
    let older: ServerMsg = serde_json::from_value(json!({"type": "sectors", "doc": {"rev": 2,
        "sectors": {"lu": [{"id": "lu-1", "title": "VOX",
        "strips": [{"instance": "band", "label": "Vox 1"}]}]}}, "undo": true}))
    .unwrap();
    assert_eq!(older, ServerMsg::Sectors { doc });
    // A document that does not parse is no message.
    let bad = json!({"type": "sectors", "doc": {"rev": 2, "sectors": {"lx": []}}});
    assert!(serde_json::from_value::<ServerMsg>(bad).is_err());
}

#[test]
fn a_sector_tick_reads_as_the_page_sends_it() {
    round_trip_client(
        ClientMsg::SectorTick {
            id: "s1".into(),
            layout: "lu-1".into(),
            strip: StripRef {
                instance: "band".into(),
                label: "Vox 1".into(),
            },
            on: true,
        },
        json!({"type": "sector_tick", "id": "s1", "layout": "lu-1",
               "strip": {"instance": "band", "label": "Vox 1"}, "on": true}),
    );
}

#[test]
fn a_sector_edit_reads_as_the_page_sends_it() {
    let strip = |label: &str| StripRef {
        instance: "band".into(),
        label: label.into(),
    };
    round_trip_client(
        ClientMsg::SectorEdit {
            id: "s2".into(),
            sectors: [(
                SectorId::Ru,
                vec![
                    SectorLayout {
                        id: "ru-1".into(),
                        title: "BAND".into(),
                        strips: vec![Some(strip("Bass")), None, Some(strip("Klavir"))],
                    },
                    SectorLayout {
                        id: "ru-2".into(),
                        title: "NEW".into(),
                        strips: Vec::new(),
                    },
                ],
            )]
            .into_iter()
            .collect(),
            rev: 4,
        },
        json!({"type": "sector_edit", "id": "s2", "rev": 4, "sectors": {"ru": [
            {"id": "ru-1", "title": "BAND",
             "strips": [{"instance": "band", "label": "Bass"}, null,
                        {"instance": "band", "label": "Klavir"}]},
            {"id": "ru-2", "title": "NEW", "strips": []}]}}),
    );
    // An older page's undo is no message the hub knows.
    assert!(
        serde_json::from_value::<ClientMsg>(json!({"type": "sector_undo", "id": "s3"})).is_err()
    );
}

#[test]
fn an_older_hubs_status_reads_with_default_sectors() {
    let status = HubStatus {
        instances: vec![],
        layout: LayoutStatus {
            rev: 1,
            error: None,
            unresolved: vec![],
            markers: MarkersStatus {
                found: 0,
                problems: vec![],
                links: vec![],
                ctrls: vec![],
            },
        },
        stage_aut: StageAutStatus {
            on: false,
            writes: 0,
        },
        clients: 0,
        remote: RemoteStatus::default(),
        client_reports: vec![],
        companion: None,
        ableset: None,
        sites: vec![],
        presenter: None,
        reverb: ReverbStatus::default(),
        fader_links: vec![],
        autotune: AutotuneStatus::default(),
        songmap: vec![],
        lufs: LufsStatus::default(),
        sectors: SectorsStatus {
            rev: 9,
            layouts: 1,
            strips: 1,
            unknown: 0,
            error: Some("expected value at line 1 column 1".into()),
        },
        colors: ColorsStatus::default(),
        mute_alarms: MuteAlarmsStatus::default(),
        mute_guards: MuteGuardsStatus::default(),
        scenes: ScenesStatus::default(),
        link: None,
        listen: crate::listen::ListenStatus::default(),
        claps: crate::claps::ClapsStatus::default(),
        takes: None,
        review: None,
        hall: None,
        voice: None,
        happening: None,
        lock: None,
        follow: None,
        silent_start: None,
        stream_proof: StreamProofStatus::default(),
        login: LoginStatus::default(),
    };
    let mut json = serde_json::to_value(&status).unwrap();
    assert!(json.get("link").is_none(), "no [link]: no field");
    assert!(json.get("takes").is_none(), "no [takes]: no field");
    assert!(json.get("happening").is_none(), "no [happening]: no field");
    assert!(json.get("lock").is_none(), "no [lock]: no field");
    assert!(json.get("review").is_none(), "no [review]: no field");
    assert!(json.get("follow").is_none(), "follows nobody: no field");
    assert_eq!(
        json["sectors"],
        json!({"rev": 9, "layouts": 1, "strips": 1, "unknown": 0,
               "error": "expected value at line 1 column 1"})
    );
    assert_eq!(
        serde_json::from_value::<HubStatus>(json.clone())
            .unwrap()
            .sectors,
        status.sectors
    );
    json.as_object_mut().unwrap().remove("sectors");
    let older: HubStatus = serde_json::from_value(json).unwrap();
    assert_eq!(older.sectors, SectorsStatus::default());
    // A status without `error` reads it as its default, and an older hub's
    // `undo` is ignored.
    let bare: SectorsStatus = serde_json::from_value(
        json!({"rev": 1, "layouts": 0, "strips": 0, "unknown": 0, "undo": true}),
    )
    .unwrap();
    assert_eq!(
        bare,
        SectorsStatus {
            rev: 1,
            layouts: 0,
            strips: 0,
            unknown: 0,
            error: None,
        }
    );
}

#[test]
fn a_set_color_reads_as_the_page_sends_it() {
    let strip = StripRef {
        instance: "band".into(),
        label: "Vox 1".into(),
    };
    round_trip_client(
        ClientMsg::SetColor {
            id: "c1".into(),
            strip: strip.clone(),
            color: Some(crate::colors::ColorKey::Pink),
        },
        json!({"type": "set_color", "id": "c1",
               "strip": {"instance": "band", "label": "Vox 1"}, "color": "pink"}),
    );
    // NONE is `null`.
    round_trip_client(
        ClientMsg::SetColor {
            id: "c2".into(),
            strip,
            color: None,
        },
        json!({"type": "set_color", "id": "c2",
               "strip": {"instance": "band", "label": "Vox 1"}, "color": null}),
    );
    // A key the palette does not hold is no message.
    let bad = json!({"type": "set_color", "id": "c3",
                     "strip": {"instance": "band", "label": "Vox 1"}, "color": "gold"});
    assert!(serde_json::from_value::<ClientMsg>(bad).is_err());
}

#[test]
fn the_colors_message_carries_the_document() {
    let doc = crate::colors::ColorsDoc::empty().with(
        &StripRef {
            instance: "band".into(),
            label: "Vox 1".into(),
        },
        Some(crate::colors::ColorKey::Teal),
    );
    let msg = ServerMsg::Colors { doc };
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "colors", "doc": {"colors": {"band": {"Vox 1": "teal"}}}})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn the_colors_status_reads_as_written_and_defaults_for_an_older_hub() {
    let status = ColorsStatus {
        strips: 3,
        unknown: 1,
        error: Some("bad".into()),
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json, json!({"strips": 3, "unknown": 1, "error": "bad"}));
    assert_eq!(
        serde_json::from_value::<ColorsStatus>(json).unwrap(),
        status
    );
    let bare: ColorsStatus = serde_json::from_value(json!({"strips": 0, "unknown": 0})).unwrap();
    assert_eq!(bare, ColorsStatus::default());
    assert_eq!(
        serde_json::to_value(ColorsStatus::default()).unwrap(),
        json!({"strips": 0, "unknown": 0})
    );
}

#[test]
fn a_set_mute_alarm_reads_as_the_page_sends_it() {
    let strip = StripRef {
        instance: "band".into(),
        label: "Vox 1".into(),
    };
    round_trip_client(
        ClientMsg::SetMuteAlarm {
            id: "a1".into(),
            strip: strip.clone(),
            on: true,
        },
        json!({"type": "set_mute_alarm", "id": "a1",
               "strip": {"instance": "band", "label": "Vox 1"}, "on": true}),
    );
    round_trip_client(
        ClientMsg::SetMuteAlarm {
            id: "a2".into(),
            strip,
            on: false,
        },
        json!({"type": "set_mute_alarm", "id": "a2",
               "strip": {"instance": "band", "label": "Vox 1"}, "on": false}),
    );
    // `on` is a bool, never a word.
    let bad = json!({"type": "set_mute_alarm", "id": "a3",
                     "strip": {"instance": "band", "label": "Vox 1"}, "on": "yes"});
    assert!(serde_json::from_value::<ClientMsg>(bad).is_err());
}

#[test]
fn the_mute_alarms_message_carries_the_document() {
    let doc = crate::mute_alarms::MuteAlarmsDoc::empty().with(
        &StripRef {
            instance: "band".into(),
            label: "Vox 1".into(),
        },
        true,
    );
    let msg = ServerMsg::MuteAlarms { doc };
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "mute_alarms", "doc": {"mute_alarms": {"band": ["Vox 1"]}}})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn the_mute_alarms_status_reads_as_written_and_defaults_for_an_older_hub() {
    let status = MuteAlarmsStatus {
        strips: 3,
        unknown: 1,
        error: Some("bad".into()),
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json, json!({"strips": 3, "unknown": 1, "error": "bad"}));
    assert_eq!(
        serde_json::from_value::<MuteAlarmsStatus>(json).unwrap(),
        status
    );
    assert_eq!(
        serde_json::to_value(MuteAlarmsStatus::default()).unwrap(),
        json!({"strips": 0, "unknown": 0})
    );
}

#[test]
fn the_recording_watch_says_each_state() {
    let cases = [
        (false, false, 0, RecWatch::Off, "off"),
        (false, false, 1, RecWatch::Off, "off"),
        (true, false, 0, RecWatch::Off, "off"),
        (false, true, 0, RecWatch::Ready, "ready"),
        (false, true, 2, RecWatch::Ready, "ready"),
        (true, true, 1, RecWatch::Recording, "recording"),
        (true, false, 1, RecWatch::NotRec, "not_rec"),
        (true, true, 0, RecWatch::NoArm, "no_arm"),
    ];
    for (playing, record, armed, watch, name) in cases {
        assert_eq!(RecWatch::of(playing, record, armed), watch);
        assert_eq!(watch.name(), name);
    }
}

#[test]
fn the_recording_state_counts_its_armed_tracks_and_says_its_watch() {
    let track = |index, arm| RecTrack {
        index,
        name: format!("Vox {index}"),
        arm,
    };
    let state = RecState {
        playing: Some(true),
        record_mode: Some(true),
        tracks: vec![track(1, true), track(2, false), track(4, true)],
        takes: None,
    };
    assert_eq!(state.armed(), 2);
    assert_eq!(state.watch(), RecWatch::Recording);
    round_trip_server(
        ServerMsg::Rec(state.clone()),
        json!({"type": "rec", "playing": true, "record_mode": true, "tracks": [
            {"index": 1, "name": "Vox 1", "arm": true},
            {"index": 2, "name": "Vox 2", "arm": false},
            {"index": 4, "name": "Vox 4", "arm": true},
        ]}),
    );
    // Nothing heard: no state but off, playing unknown is not playing.
    assert_eq!(RecState::default().watch(), RecWatch::Off);
    let unheard = RecState {
        playing: None,
        record_mode: Some(true),
        tracks: state.tracks.clone(),
        takes: None,
    };
    assert_eq!(unheard.watch(), RecWatch::Ready);
    let unheard = RecState {
        playing: Some(true),
        record_mode: None,
        tracks: state.tracks,
        takes: None,
    };
    assert_eq!(unheard.watch(), RecWatch::NotRec);
}

#[test]
fn the_takes_say_the_watch_while_arrangement_record_is_off() {
    // Playing, a helper track armed.
    let state = |record_mode, takes| RecState {
        playing: Some(true),
        record_mode,
        tracks: vec![RecTrack {
            index: 5,
            name: "Vox 1 REC take".into(),
            arm: true,
        }],
        takes: Some(takes),
    };
    let cases = [
        (TakesWatch::Off, RecWatch::Off),
        (TakesWatch::Ready, RecWatch::Ready),
        (TakesWatch::Recording, RecWatch::Recording),
        (TakesWatch::NotRec, RecWatch::NotRec),
        // The switch is not known: the old way's word.
        (TakesWatch::Unknown, RecWatch::NotRec),
    ];
    for (takes, watch) in cases {
        for record_mode in [Some(false), None] {
            let state = state(record_mode, takes);
            assert_eq!(state.watch(), watch, "{takes:?} {record_mode:?}");
            assert_eq!(state.arrangement(), RecWatch::NotRec);
        }
        // Arrangement record on: as ever, whatever the takes say.
        assert_eq!(state(Some(true), takes).watch(), RecWatch::Recording);
        let mut unarmed = state(Some(true), takes);
        unarmed.tracks.clear();
        assert_eq!(unarmed.watch(), RecWatch::NoArm);
    }
    round_trip_server(
        ServerMsg::Rec(state(Some(false), TakesWatch::NotRec)),
        json!({"type": "rec", "playing": true, "record_mode": false, "tracks": [
            {"index": 5, "name": "Vox 1 REC take", "arm": true},
        ], "takes": "not_rec"}),
    );
}

#[test]
fn a_set_mute_guard_reads_as_the_page_sends_it() {
    let strip = StripRef {
        instance: "band".into(),
        label: "Vox 1".into(),
    };
    round_trip_client(
        ClientMsg::SetMuteGuard {
            id: "g1".into(),
            strip: strip.clone(),
            on: true,
        },
        json!({"type": "set_mute_guard", "id": "g1",
               "strip": {"instance": "band", "label": "Vox 1"}, "on": true}),
    );
    round_trip_client(
        ClientMsg::SetMuteGuard {
            id: "g2".into(),
            strip,
            on: false,
        },
        json!({"type": "set_mute_guard", "id": "g2",
               "strip": {"instance": "band", "label": "Vox 1"}, "on": false}),
    );
    let bad = json!({"type": "set_mute_guard", "id": "g3",
                     "strip": {"instance": "band", "label": "Vox 1"}, "on": 1});
    assert!(serde_json::from_value::<ClientMsg>(bad).is_err());
}

#[test]
fn the_claps_messages_read_as_the_page_sends_them() {
    round_trip_client(
        ClientMsg::ClapTap {
            t: 1_790_000_000_123.5,
        },
        json!({"type": "clap_tap", "t": 1_790_000_000_123.5}),
    );
    round_trip_client(
        ClientMsg::ClapBeat { beat: 3, on: false },
        json!({"type": "clap_beat", "beat": 3, "on": false}),
    );
    round_trip_client(ClientMsg::ClapStop, json!({"type": "clap_stop"}));
    let bad = json!({"type": "clap_beat", "beat": -1, "on": true});
    assert!(serde_json::from_value::<ClientMsg>(bad).is_err());
    let state = ServerMsg::Claps(crate::claps::ClapsState {
        state: crate::claps::ClapsPhase::On,
        pattern: [false, true, false, true],
        beat: Some(17.25),
        tempo: Some(124.0),
    });
    assert_eq!(
        serde_json::to_value(&state).unwrap(),
        json!({"type": "claps", "state": "on", "pattern": [false, true, false, true],
               "beat": 17.25, "tempo": 124.0})
    );
}

#[test]
fn the_mute_guards_message_carries_the_document() {
    let doc = crate::mute_guards::MuteGuardsDoc::empty().with(
        &StripRef {
            instance: "band".into(),
            label: "Vox 1".into(),
        },
        true,
    );
    let msg = ServerMsg::MuteGuards { doc };
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "mute_guards", "doc": {"mute_guards": {"band": ["Vox 1"]}}})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn a_set_scene_rule_reads_as_the_page_sends_it() {
    let strip = StripRef {
        instance: "band".into(),
        label: "Vox 1".into(),
    };
    round_trip_client(
        ClientMsg::SetSceneRule {
            id: "s1".into(),
            strip: strip.clone(),
            scene: "intro".into(),
            rule: Some(crate::scenes::SceneRule {
                db: Some(-10.0),
                mute: Some(crate::scenes::SceneMute::Unmute),
                time_ms: 2000,
            }),
        },
        json!({"type": "set_scene_rule", "id": "s1",
               "strip": {"instance": "band", "label": "Vox 1"}, "scene": "intro",
               "rule": {"db": -10.0, "mute": "unmute", "time_ms": 2000}}),
    );
    round_trip_client(
        ClientMsg::SetSceneRule {
            id: "s2".into(),
            strip,
            scene: "intro".into(),
            rule: None,
        },
        json!({"type": "set_scene_rule", "id": "s2",
               "strip": {"instance": "band", "label": "Vox 1"}, "scene": "intro",
               "rule": null}),
    );
}

#[test]
fn the_scenes_and_scene_messages_carry_the_document_and_the_scene() {
    let doc = crate::scenes::heard(&crate::scenes::ScenesDoc::empty(), "intro").unwrap();
    let msg = ServerMsg::Scenes { doc };
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "scenes", "doc": {"known": ["intro"], "rules": {}}})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
    let scene = ServerMsg::Scene {
        name: "talk".into(),
        at_ms: 1_700_000_000_000.0,
        moved: 2,
        live: true,
    };
    let json = serde_json::to_value(&scene).unwrap();
    assert_eq!(
        json,
        json!({"type": "scene", "name": "talk", "at_ms": 1_700_000_000_000.0, "moved": 2, "live": true})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), scene);
    // An older hub's message: not live.
    let older = json!({"type": "scene", "name": "talk", "at_ms": 1.0, "moved": 0});
    assert!(matches!(
        serde_json::from_value::<ServerMsg>(older).unwrap(),
        ServerMsg::Scene { live: false, .. }
    ));
}

#[test]
fn the_happening_message_says_what_goes_on_since_when() {
    let msg = ServerMsg::Happening {
        kind: crate::happening::HappeningKind::Speech,
        since_ms: 1_700_000_000_000,
    };
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "happening", "kind": "speech", "since_ms": 1_700_000_000_000_i64})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn the_lock_message_says_who_works_in_the_sets() {
    let msg = ServerMsg::Lock(crate::lock::LockView {
        sets: vec![crate::lock::SetLock {
            id: "band-live".into(),
            state: crate::lock::LockState::Event,
            who: Some("service".into()),
            since: Some(1),
            until: Some(2),
        }],
        error: None,
    });
    let json = serde_json::to_value(&msg).unwrap();
    let set = json!({"id": "band-live", "state": "event", "who": "service",
        "since": 1, "until": 2});
    assert_eq!(json, json!({"type": "lock", "sets": [set]}));
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn the_voices_message_says_how_the_recording_stands() {
    let msg = ServerMsg::Voice(crate::voice::VoiceState {
        phase: crate::voice::VoicePhase::Recording,
        for_ms: 1_500,
        mics: 5,
        of: 6,
        why: None,
    });
    let json = serde_json::to_value(&msg).unwrap();
    assert_eq!(
        json,
        json!({"type": "voice", "phase": "recording", "for_ms": 1500, "mics": 5, "of": 6})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), msg);
}

#[test]
fn the_halls_messages_carry_their_words_beside_the_type() {
    let ask = ClientMsg::Hall(HallAsk::Place { at_ms: 4_200 });
    let json = serde_json::to_value(&ask).unwrap();
    assert_eq!(json, json!({"type": "hall", "ask": "place", "at_ms": 4200}));
    assert_eq!(serde_json::from_value::<ClientMsg>(json).unwrap(), ask);
    let told = ServerMsg::Hall(HallState::default());
    let json = serde_json::to_value(&told).unwrap();
    assert_eq!(
        json,
        json!({"type": "hall", "phase": "off", "now_ms": 0, "at_ms": 0})
    );
    assert_eq!(serde_json::from_value::<ServerMsg>(json).unwrap(), told);
}

#[test]
fn an_older_hubs_lufs_status_reads_with_no_history() {
    let status: LufsStatus = serde_json::from_value(json!({"strips": []})).unwrap();
    assert_eq!(status.history, LufsHistoryStatus::default());
}
