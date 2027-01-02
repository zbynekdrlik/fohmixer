use fohmixer_proto::client::SetItem;
use serde_json::json;

use super::*;

fn online(set_name: &str) -> InstanceView {
    InstanceView {
        online: true,
        busy: false,
        set_name: set_name.to_string(),
        linked: false,
        script_missing: false,
        smixer: false,
        not_playing: None,
    }
}

fn value(sub: &str, value: f64) -> ValueItem {
    ValueItem::value(sub, json!(value), None)
}

fn set(instance: &str) -> ClientMsg {
    ClientMsg::Set {
        instance: instance.into(),
        target: "live_set tracks 0 mixer_device volume".into(),
        prop: "value".into(),
        value: json!(0.5),
        seq: 1,
        t: 0.0,
        is_final: true,
    }
}

fn sets(instances: &[&str]) -> ClientMsg {
    let item = |instance: &&str| SetItem {
        instance: (*instance).to_string(),
        target: "live_set tracks 0".into(),
        prop: "mute".into(),
        value: json!(true),
        seq: 1,
        t: 0.0,
        is_final: true,
    };
    ClientMsg::Sets {
        sets: instances.iter().map(item).collect(),
    }
}

#[test]
fn an_instance_waits_until_its_layout_is_on_screen() {
    let mut places = Places::default();
    assert!(!places.any());
    assert!(!places.waits("mbc", &online("a"), None), "shown: at once");
    assert!(!places.any());
    assert!(places.waits("mbc", &online("a"), Some(7)));
    assert!(places.any());
    assert_eq!(places.known(6), Vec::new(), "an older layout's read");
    assert!(places.any());
    let back = places.known(7);
    assert_eq!(back.len(), 1);
    assert_eq!(
        (back[0].name.as_str(), &back[0].view),
        ("mbc", &online("a"))
    );
    assert!(!places.any());
    // One more change meanwhile: the page read the newer layout.
    assert!(places.waits("mbc", &online("a"), Some(7)));
    assert_eq!(places.known(8).len(), 1);
}

#[test]
fn its_values_wait_with_it_each_keys_last() {
    let mut places = Places::default();
    assert_eq!(
        places.keep(Some("mbc"), value("k", 0.1)),
        Some(value("k", 0.1)),
        "nothing waits"
    );
    places.waits("mbc", &online("a"), Some(7));
    assert_eq!(places.keep(Some("mbc"), value("k", 0.1)), None);
    assert_eq!(places.keep(Some("mbc"), value("l", 0.2)), None);
    // Its state again (busy, another name) keeps them.
    assert!(places.waits("mbc", &online("b"), Some(8)));
    assert_eq!(places.keep(Some("mbc"), value("k", 0.3)), None);
    assert_eq!(
        places.keep(Some("band"), value("b", 0.4)),
        Some(value("b", 0.4)),
        "another instance's"
    );
    assert_eq!(places.keep(None, value("x", 0.5)), Some(value("x", 0.5)));
    let mut back = places.known(8);
    assert_eq!(back.len(), 1, "one instance, once");
    let back = back.remove(0);
    assert_eq!(back.view, online("b"));
    assert_eq!(
        back.into_items().collect::<Vec<_>>(),
        vec![value("k", 0.3), value("l", 0.2)]
    );
}

#[test]
fn a_write_to_it_stays_with_the_page() {
    let mut places = Places::default();
    assert!(!places.holds(&set("mbc")));
    places.waits("mbc", &online("a"), Some(7));
    assert!(places.holds(&set("mbc")));
    assert!(!places.holds(&set("band")));
    assert!(places.holds(&sets(&["band", "mbc"])));
    assert!(!places.holds(&sets(&["band"])));
    assert!(!places.holds(&ClientMsg::Ping {
        n: 1,
        t: 0.0,
        rtt: None,
        rtt_n: None,
    }));
}

#[test]
fn an_instance_that_goes_away_or_a_closed_socket_ends_the_wait() {
    let mut places = Places::default();
    places.waits("mbc", &online("a"), Some(7));
    places.waits("band", &online("s"), Some(7));
    assert!(!places.waits("mbc", &online("a"), None));
    assert!(!places.holds(&set("mbc")));
    assert!(places.holds(&set("band")));
    places.closed();
    assert!(!places.any());
    assert_eq!(LAYOUT_RETRY_MS, 2_000);
}

#[test]
fn the_page_knows_which_instances_are_there() {
    // #329: a new layout ends the open writes of the ones that are not,
    // also when their own word comes after the layout.
    let away = InstanceView {
        online: false,
        ..online("")
    };
    let all = BTreeMap::from([
        ("band".to_string(), online("a")),
        ("master".to_string(), away.clone()),
        ("mbc".to_string(), away),
    ]);
    assert_eq!(super::online(&all), ["band"]);
    assert_eq!(super::offline(&all), ["master", "mbc"]);
}
