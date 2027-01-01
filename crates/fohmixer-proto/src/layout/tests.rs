use super::*;
use serde_json::json;

fn track(name: &str) -> Value {
    json!({"instance": "band", "anchor": {"kind": "track", "name": name}})
}

/// A small valid layout: a cue page of toggles; the FOH page with a rail,
/// a nested pager beside fixed strips and a second row; a third page of
/// one stage button without STAGE AUT; TechAlert on every page.
fn sample() -> Value {
    json!({
        "schema": 2,
        "default_page": "foh",
        "pages": [
            {"id": "cue", "title": "Cue", "rows": [{"sections": [
                {"kind": "group", "id": "cue-1", "controls": [
                    {"kind": "param_toggle", "label": "Vox 1 TU", "press": "toggle",
                     "targets": [{"binding": track("Vox 1 stream"), "prop": "mute", "on": false, "off": true}]}]}]}]},
            {"id": "foh", "title": "FOH",
             "rail": [
                {"kind": "stage", "binding": track("Mics Stage #"), "aut": true, "label": "STAGE"},
                {"kind": "solo", "binding": track("Vocals Repro grp#"), "label": "Vocals"},
                {"kind": "param_toggle", "label": "REVERB", "press": "toggle", "color": "#F39420",
                 "targets": [{"binding": track("Rev #"), "prop": "mute", "on": false, "off": true}]}],
             "rows": [
                {"sections": [
                    {"kind": "pager", "id": "foh-pager", "default_page": "stage", "pages": [
                        {"id": "stage", "title": "STAGE", "sections": [
                            {"kind": "group", "id": "stage-1", "title": "STAGE", "color": "#1E3A1E", "controls": [
                                {"kind": "strip", "binding": track("Klavir #"), "strip_kind": "standard", "mute_guard": true}]}]},
                        {"id": "others", "title": "OTHERS", "sections": []}]},
                    {"kind": "group", "id": "foh-2", "controls": [
                        {"kind": "strip", "binding": track("Podklady #"), "strip_kind": "standard", "wide": true}]}]},
                {"sections": [
                    {"kind": "group", "id": "foh-3", "title": "EFFECTS", "color": "#636363", "controls": [
                        {"kind": "strip",
                         "binding": {"instance": "master", "anchor": {"kind": "return", "name": "A-Rev"}},
                         "strip_kind": "return"},
                        {"kind": "param_fader", "label": "Podklady All",
                         "targets": [{"binding": {"instance": "band", "anchor": {"kind": "track", "name": "Stems grp#"},
                                                  "path": "mixer_device volume"},
                                      "prop": "value", "scale": "cc_linear"}]}]}],
                 "weight": 0.8}]},
            {"id": "more", "title": "More", "rows": [{"sections": [
                {"kind": "group", "id": "more-1", "controls": [{"kind": "stage", "binding": track("Mics Stage #"), "label": "STAGE"}]}]}]}
        ],
        "global": [
            {"kind": "alert", "binding": track("TechAlert #"), "period_ms": 300, "label": "TechAlert"}
        ],
        "config": {"fader_shaping": true},
        "report": {"dropped": []}
    })
}

fn parse(value: Value) -> Layout {
    serde_json::from_value(value).expect("the layout parses")
}

fn errors(value: Value) -> Vec<String> {
    parse(value)
        .validate()
        .into_iter()
        .map(|e| e.to_string())
        .collect()
}

fn foh_row(v: &mut Value, row: usize) -> &mut Value {
    &mut v["pages"][1]["rows"][row]["sections"]
}

#[test]
fn the_sample_parses_validates_and_round_trips() {
    let layout = parse(sample());
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(layout.default_page, "foh");
    let foh = &layout.pages[1];
    assert_eq!(foh.rail.len(), 3);
    assert_eq!(foh.rows.len(), 2);
    assert_eq!(foh.rows[0].weight, 1.0);
    assert_eq!(foh.rows[1].weight, 0.8);
    let pager = foh.pager().expect("the nested pager");
    assert_eq!(pager.id, "foh-pager");
    assert_eq!(pager.pages.len(), 2);
    assert_eq!(layout.pages[0].pager(), None);
    // Defaults are omitted, so the file reads back exactly as written.
    assert_eq!(serde_json::to_value(&layout).unwrap(), sample());
}

/// The FOH page's EFFECTS group (its lower row's first section).
fn layout_sample_group(layout: &Layout) -> Section {
    layout.pages[1].rows[1].sections[0].clone()
}

#[test]
fn defaults_are_filled_and_omitted() {
    let layout = parse(json!({
        "schema": 2, "default_page": "p",
        "pages": [{"id": "p", "title": "P", "rows": [{"sections": [{"kind": "group", "controls": [
            {"kind": "strip", "binding": track("A"), "strip_kind": "standard"},
            {"kind": "stage", "binding": track("M")}]}]}]}]
    }));
    assert_eq!(layout.validate(), vec![]);
    let page = &layout.pages[0];
    assert!(page.rail.is_empty());
    assert_eq!(page.rows[0].weight, 1.0);
    let Section::Group(group) = &page.rows[0].sections[0] else {
        panic!("a group")
    };
    assert_eq!(group.id, None);
    let Control::Strip(strip) = &group.controls[0] else {
        panic!("a strip")
    };
    assert!(!strip.wide);
    assert!(!strip.mute_guard);
    assert!(!strip.pinned);
    assert_eq!(layout.global, vec![]);
    assert_eq!(layout.config, LayoutConfig::default());
    let back = serde_json::to_value(&layout).unwrap();
    assert!(back.get("global").is_none(), "{back}");
    assert!(back["pages"][0].get("rail").is_none(), "{back}");
    assert!(
        back["pages"][0]["rows"][0].get("weight").is_none(),
        "{back}"
    );
    let strip = &back["pages"][0]["rows"][0]["sections"][0]["controls"][0];
    assert!(
        strip.get("wide").is_none()
            && strip.get("mute_guard").is_none()
            && strip.get("pinned").is_none(),
        "{strip}"
    );
    // A pinned strip (#63) is read and written.
    let mut v = sample();
    v["pages"][1]["rows"][0]["sections"][1]["controls"][0]["pinned"] = json!(true);
    let pinned = parse(v);
    let Section::Group(group) = &pinned.pages[1].rows[0].sections[1] else {
        panic!("a group")
    };
    assert!(matches!(&group.controls[0], Control::Strip(s) if s.pinned));
    assert!(group.controls[0].pinned());
    let Section::Group(unpinned) = &layout_sample_group(&pinned) else {
        panic!("a group")
    };
    assert!(!unpinned.controls[0].pinned(), "a strip not marked");
    assert!(!pinned.global[0].pinned(), "no other control is pinned");
    assert_eq!(
        serde_json::to_value(&pinned).unwrap()["pages"][1]["rows"][0]["sections"][1]["controls"][0]
            ["pinned"],
        json!(true)
    );
    let stage = &back["pages"][0]["rows"][0]["sections"][0]["controls"][1];
    assert!(
        stage.get("aut").is_none() && stage.get("label").is_none(),
        "{stage}"
    );
    // An alert without a guard; with one, it is written.
    let mut v = sample();
    let unguarded = serde_json::to_value(parse(v.clone())).unwrap();
    assert!(unguarded["global"][0].get("mute_guard").is_none());
    v["global"][0]["mute_guard"] = json!(true);
    let guarded = parse(v);
    assert!(matches!(
        guarded.global[0],
        Control::Alert {
            mute_guard: true,
            ..
        }
    ));
    assert_eq!(
        serde_json::to_value(&guarded).unwrap()["global"][0]["mute_guard"],
        json!(true)
    );
    // A weight other than 1 is written.
    let mut v = sample();
    v["pages"][1]["rows"][0]["weight"] = json!(2.0);
    let back = serde_json::to_value(parse(v)).unwrap();
    assert_eq!(back["pages"][1]["rows"][0]["weight"], json!(2.0));
}

#[test]
fn a_hub_toggle_no_longer_parses() {
    // D18 (#104): STAGE AUT is the stage control's `aut`; its toggle left.
    let v = json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rail": [{"kind": "hub_toggle", "key": "stage_aut", "label": "STAGE AUT"}]}]});
    let err = serde_json::from_value::<Layout>(v).unwrap_err().to_string();
    assert!(err.contains("unknown variant `hub_toggle`"), "{err}");
}

#[test]
fn an_unknown_kind_does_not_parse() {
    let mut v = sample();
    v["global"][0]["kind"] = json!("battery");
    assert!(serde_json::from_value::<Layout>(v).is_err());
    // REFRESH ALL is gone (#58): the hub keeps every binding current itself.
    let mut v = sample();
    v["global"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "refresh", "label": "REFRESH ALL"}));
    let refused = serde_json::from_value::<Layout>(v).unwrap_err();
    assert!(
        refused.to_string().contains("unknown variant `refresh`"),
        "{refused}"
    );
    // So is the static text (#58): it held the TouchOSC Conf page's lines.
    let mut v = sample();
    v["pages"][2]["rows"][0]["sections"][0]["controls"]
        .as_array_mut()
        .unwrap()
        .push(json!({"kind": "text", "text": "unfold_band: 'Vocals Repro grp#'"}));
    let refused = serde_json::from_value::<Layout>(v).unwrap_err();
    assert!(
        refused.to_string().contains("unknown variant `text`"),
        "{refused}"
    );
    let mut v = sample();
    foh_row(&mut v, 1)[0]["kind"] = json!("area");
    assert!(serde_json::from_value::<Layout>(v).is_err());
    let mut v = sample();
    foh_row(&mut v, 1)[0]["controls"][0]["strip_kind"] = json!("narrow");
    assert!(serde_json::from_value::<Layout>(v).is_err());
}

/// Every object of the sample that denies unknown fields, by number.
fn place(v: &mut Value, i: usize) -> &mut Value {
    match i {
        0 => v,
        1 => &mut v["pages"][1],
        2 => &mut v["pages"][1]["rows"][0],
        3 => &mut v["pages"][1]["rows"][0]["sections"][0],
        4 => &mut v["pages"][1]["rows"][0]["sections"][0]["pages"][0],
        5 => &mut v["pages"][1]["rows"][0]["sections"][1],
        6 => &mut v["pages"][1]["rows"][0]["sections"][1]["controls"][0],
        7 => &mut v["pages"][1]["rail"][0],
        8 => &mut v["pages"][1]["rail"][1],
        9 => &mut v["pages"][1]["rail"][2],
        10 => &mut v["global"][0],
        _ => &mut v["pages"][2]["rows"][0]["sections"][0]["controls"][0],
    }
}

#[test]
fn unknown_fields_do_not_parse() {
    for i in 0..=11 {
        let mut v = sample();
        place(&mut v, i)["frame"] = json!({"x": 0});
        assert!(serde_json::from_value::<Layout>(v).is_err(), "place {i}");
    }
}

#[test]
fn the_schema_pages_and_default_pages_are_checked() {
    let mut v = sample();
    v["schema"] = json!(1);
    v["default_page"] = json!("worship");
    assert_eq!(
        errors(v),
        vec![
            "schema: schema 1 is not 2".to_string(),
            r#"default_page: "worship" is not a page"#.to_string(),
        ]
    );
    let mut v = sample();
    v["pages"] = json!([]);
    assert_eq!(errors(v), vec!["pages: no pages".to_string()]);
    let mut v = sample();
    foh_row(&mut v, 0)[0]["default_page"] = json!("band-b");
    assert_eq!(
        errors(v),
        vec![r#"pages[1].rows[0].sections[0]: default page "band-b" is not a page"#.to_string()]
    );
    let mut v = sample();
    foh_row(&mut v, 0)[0]["pages"] = json!([]);
    assert_eq!(
        errors(v),
        vec!["pages[1].rows[0].sections[0]: no pages".to_string()]
    );
}

#[test]
fn ids_are_unique_across_pages_sub_pages_and_sections() {
    // A sub-page named like a top-level page.
    let mut v = sample();
    foh_row(&mut v, 0)[0]["pages"][1]["id"] = json!("more");
    assert_eq!(
        errors(v),
        vec![r#"pages[2]: duplicate id "more""#.to_string()]
    );
    // Two groups, and a group named like the pager.
    let mut v = sample();
    foh_row(&mut v, 1)[0]["id"] = json!("foh-2");
    foh_row(&mut v, 0)[1]["id"] = json!("foh-pager");
    assert_eq!(
        errors(v),
        vec![r#"pages[1].rows[0].sections[1]: duplicate id "foh-pager""#.to_string()]
    );
    let mut v = sample();
    foh_row(&mut v, 1)[0]["id"] = json!("foh-2");
    assert_eq!(
        errors(v),
        vec![r#"pages[1].rows[1].sections[0]: duplicate id "foh-2""#.to_string()]
    );
    // An empty id is never allowed.
    let mut v = sample();
    v["pages"][0]["id"] = json!("");
    v["default_page"] = json!("foh");
    foh_row(&mut v, 0)[0]["id"] = json!("");
    assert_eq!(
        errors(v),
        vec![
            "pages[0]: empty id".to_string(),
            "pages[1].rows[0].sections[0]: empty id".to_string(),
        ]
    );
}

#[test]
fn a_page_has_at_most_one_pager_and_a_pager_holds_none() {
    let mut v = sample();
    let mut second = foh_row(&mut v, 0)[0].clone();
    second["id"] = json!("foh-pager-2");
    second["pages"][0]["id"] = json!("stage-2");
    second["pages"][1]["id"] = json!("others-2");
    second["default_page"] = json!("stage-2");
    second["pages"][0]["sections"] = json!([]);
    foh_row(&mut v, 1)
        .as_array_mut()
        .unwrap()
        .push(second.clone());
    assert_eq!(
        errors(v),
        vec!["pages[1].rows[1].sections[1]: a second pager on the page".to_string()]
    );
    let mut v = sample();
    foh_row(&mut v, 0)[0]["pages"][1]["sections"] = json!([second]);
    assert_eq!(
        errors(v),
        vec![
            "pages[1].rows[0].sections[0].pages[1].sections[0]: a pager inside a pager".to_string()
        ]
    );
    // One pager on each of two pages is fine.
    let mut v = sample();
    v["pages"][0]["rows"][0]["sections"]
        .as_array_mut()
        .unwrap()
        .push(second);
    assert_eq!(errors(v), Vec::<String>::new());
}

#[test]
fn a_row_weight_is_above_zero() {
    for bad in [json!(0.0), json!(-1.0)] {
        let mut v = sample();
        v["pages"][1]["rows"][1]["weight"] = bad.clone();
        assert_eq!(
            errors(v),
            vec![format!(
                "pages[1].rows[1]: weight {} is not above 0",
                bad.as_f64().unwrap()
            )]
        );
    }
    // Not writable in JSON, but a layout built in code is checked too.
    let mut layout = parse(sample());
    layout.pages[1].rows[1].weight = f64::NAN;
    let errors: Vec<String> = layout.validate().iter().map(|e| e.to_string()).collect();
    assert_eq!(errors, vec!["pages[1].rows[1]: weight NaN is not above 0"]);
    let mut layout = parse(sample());
    layout.pages[1].rows[1].weight = 0.001;
    assert_eq!(layout.validate(), vec![]);
}

#[test]
fn a_bad_path_is_an_error() {
    let mut v = sample();
    foh_row(&mut v, 1)[0]["controls"][1]["targets"][0]["binding"]["path"] =
        json!("devices[name=Latencies parameters 1");
    assert_eq!(
        errors(v),
        vec![
            "pages[1].rows[1].sections[0].controls[1].targets[0]: path: syntax: unterminated [name="
                .to_string()
        ]
    );
}

#[test]
fn param_targets_need_a_prop_and_their_values_or_scale() {
    let mut v = sample();
    v["pages"][1]["rail"][2]["targets"][0]["prop"] = json!("");
    v["pages"][1]["rail"][2]["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("off");
    foh_row(&mut v, 1)[0]["controls"][1]["targets"] = json!([]);
    assert_eq!(
        errors(v),
        vec![
            "pages[1].rail[2].targets[0]: target without a prop".to_string(),
            "pages[1].rail[2].targets[0]: a toggle target needs on and off".to_string(),
            "pages[1].rows[1].sections[0].controls[1]: no targets".to_string(),
        ]
    );
    let mut v = sample();
    foh_row(&mut v, 1)[0]["controls"][1]["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("scale");
    v["pages"][1]["rail"][2]["targets"][0]
        .as_object_mut()
        .unwrap()
        .remove("on");
    assert_eq!(
        errors(v),
        vec![
            "pages[1].rail[2].targets[0]: a toggle target needs on and off".to_string(),
            "pages[1].rows[1].sections[0].controls[1].targets[0]: a fader target needs a scale"
                .to_string(),
        ]
    );
    let mut v = sample();
    v["pages"][0]["rows"][0]["sections"][0]["controls"][0]["targets"] = json!([]);
    assert_eq!(
        errors(v),
        vec!["pages[0].rows[0].sections[0].controls[0]: no targets".to_string()]
    );
}

#[test]
fn bindings_need_an_instance_and_a_name() {
    let mut v = sample();
    v["pages"][1]["rail"][1]["binding"]["instance"] = json!("");
    v["global"][0]["binding"]["anchor"] = json!({"kind": "return", "name": ""});
    v["pages"][1]["rail"][0]["binding"]["anchor"] = json!({"kind": "track", "name": ""});
    foh_row(&mut v, 1)[0]["controls"][0]["binding"]["instance"] = json!("");
    assert_eq!(
        errors(v),
        vec![
            "pages[1].rail[0].binding: anchor without a name".to_string(),
            "pages[1].rail[1].binding: binding without an instance".to_string(),
            "pages[1].rows[1].sections[0].controls[0].binding: binding without an instance"
                .to_string(),
            "global[0].binding: anchor without a name".to_string(),
        ]
    );
}

#[test]
fn colors_and_alerts_are_checked() {
    let mut v = sample();
    foh_row(&mut v, 1)[0]["color"] = json!("grey");
    v["pages"][1]["rail"][2]["color"] = json!("#F3942");
    v["global"][0]["period_ms"] = json!(0);
    assert_eq!(
        errors(v),
        vec![
            r##"pages[1].rail[2].color: "#F3942" is not #RRGGBB or #RRGGBBAA"##.to_string(),
            r#"pages[1].rows[1].sections[0].color: "grey" is not #RRGGBB or #RRGGBBAA"#.to_string(),
            "global[0]: alert period 0 ms".to_string(),
        ]
    );
}

#[test]
fn colors_are_six_or_eight_hex_digits() {
    for ok in ["#000000", "#bbffa656", "#A0B1C2"] {
        assert!(is_color(ok), "{ok}");
    }
    for bad in ["000000", "#00000", "#0000000", "#GG0000", "#000000000", ""] {
        assert!(!is_color(bad), "{bad}");
    }
}

#[test]
fn binding_targets_follow_the_anchor() {
    let b = |anchor: Anchor, path: Option<&str>| Binding {
        instance: "band".into(),
        anchor,
        path: path.map(str::to_string),
    };
    assert_eq!(
        b(
            Anchor::Track {
                name: "Klavir #".into()
            },
            None
        )
        .target()
        .unwrap(),
        "live_set tracks[name=Klavir #]"
    );
    assert_eq!(
        b(
            Anchor::Track {
                name: "Vocal 1 repro#".into()
            },
            Some("devices[name=EQ Eight]  parameters 1")
        )
        .target()
        .unwrap(),
        "live_set tracks[name=Vocal 1 repro#] devices[name=EQ Eight] parameters 1"
    );
    assert_eq!(
        b(
            Anchor::Return {
                name: "A-Rev]x".into()
            },
            Some("mixer_device volume")
        )
        .target()
        .unwrap(),
        r"live_set return_tracks[name=A-Rev\]x] mixer_device volume"
    );
    assert_eq!(
        b(Anchor::Master, Some("mixer_device volume"))
            .target()
            .unwrap(),
        "live_set master_track mixer_device volume"
    );
    // A marker strip's track by its index (#68).
    assert_eq!(
        b(Anchor::TrackAt { index: 12 }, None).target().unwrap(),
        "live_set tracks 12"
    );
    assert_eq!(
        b(Anchor::ReturnAt { index: 0 }, Some("mixer_device volume"))
            .target()
            .unwrap(),
        "live_set return_tracks 0 mixer_device volume"
    );
    // A mixer's strip by its id, whatever stands in it (#379).
    let strip = |id: &str| Anchor::Strip { id: id.into() };
    for (id, target) in [
        ("strip:12", "live_set strips[name=strip:12] mute"),
        ("a]b", r"live_set strips[name=a\]b] mute"),
    ] {
        assert_eq!(b(strip(id), Some("mute")).target().unwrap(), target);
    }
    assert_eq!(
        serde_json::to_value(b(strip("stream"), None)).unwrap(),
        json!({"instance": "band", "anchor": {"kind": "strip", "id": "stream"}})
    );
    assert_eq!(
        serde_json::to_value(b(Anchor::TrackAt { index: 3 }, None)).unwrap(),
        json!({"instance": "band", "anchor": {"kind": "track_at", "index": 3}})
    );
    assert_eq!(
        serde_json::to_value(b(Anchor::ReturnAt { index: 1 }, None)).unwrap(),
        json!({"instance": "band", "anchor": {"kind": "return_at", "index": 1}})
    );
    assert_eq!(b(Anchor::Song, Some("")).target().unwrap(), "live_set");
    assert_eq!(b(Anchor::Song, None).target().unwrap(), "live_set");
    assert!(b(Anchor::Master, Some("_x")).target().is_err());
    assert_eq!(
        serde_json::to_value(b(Anchor::Master, None)).unwrap(),
        json!({"instance": "band", "anchor": {"kind": "master"}})
    );
}

#[test]
fn bindings_are_listed_in_document_order() {
    let layout = parse(sample());
    let names: Vec<String> = layout
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "live_set tracks[name=Vox 1 stream]",
            "live_set tracks[name=Mics Stage #]",
            "live_set tracks[name=Vocals Repro grp#]",
            "live_set tracks[name=Rev #]",
            "live_set tracks[name=Klavir #]",
            "live_set tracks[name=Podklady #]",
            "live_set return_tracks[name=A-Rev]",
            "live_set tracks[name=Stems grp#] mixer_device volume",
            "live_set tracks[name=Mics Stage #]",
            "live_set tracks[name=TechAlert #]",
        ]
    );
    // Every sub-page of the pager counts, not only the one shown first.
    let mut v = sample();
    foh_row(&mut v, 0)[0]["pages"][1]["sections"] = json!([{"kind": "group", "controls": [
        {"kind": "strip", "binding": track("Hand1 #"), "strip_kind": "standard"}]}]);
    let layout = parse(v);
    let names: Vec<String> = layout
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert_eq!(names[5], "live_set tracks[name=Hand1 #]");
    // 10 on the pages, then TechAlert (#58: REFRESH ALL is gone; D18: the
    // STAGE AUT toggle too).
    assert_eq!(layout.controls().len(), 11);
}

#[test]
fn a_page_lists_its_controls_rail_first() {
    let layout = parse(sample());
    let kinds: Vec<&str> = layout.pages[1]
        .controls()
        .into_iter()
        .map(|c| match c {
            Control::Strip(_) => "strip",
            Control::Solo { .. } => "solo",
            Control::Stage { .. } => "stage",
            Control::ParamToggle { .. } => "param_toggle",
            Control::ParamFader { .. } => "param_fader",
            Control::Alert { .. } => "alert",
            Control::Reverb { .. } => "reverb",
            Control::Autotune { .. } => "autotune",
            Control::LufsReadout { .. } => "lufs_readout",
        })
        .collect();
    assert_eq!(
        kinds,
        vec![
            "stage",
            "solo",
            "param_toggle",
            "strip",
            "strip",
            "strip",
            "param_fader"
        ]
    );
    let section = &layout.pages[1].rows[0].sections[0];
    assert_eq!(section.groups().len(), 1);
    assert_eq!(layout.pages[1].rows[0].sections[1].groups().len(), 1);
    assert_eq!(layout.pages[2].controls()[0].bindings().len(), 1);
    assert_eq!(layout.pages[2].controls().len(), 1);
}

#[test]
fn the_strip_tracks_are_each_track_a_strip_shows_once() {
    let mut v = sample();
    // The same track twice, on another sub-page too: listed once.
    // A marker strip's track by index (#68) and a return's by index too.
    foh_row(&mut v, 0)[0]["pages"][1]["sections"] = json!([{"kind": "group", "controls": [
        {"kind": "strip", "binding": track("Podklady #"), "strip_kind": "standard"},
        {"kind": "strip", "binding": {"instance": "master", "anchor": {"kind": "track_at", "index": 4}},
         "strip_kind": "standard", "label": "Vox 2"},
        {"kind": "strip", "binding": {"instance": "band", "anchor": {"kind": "return_at", "index": 0}},
         "strip_kind": "return", "label": "Hall"}]}]);
    let layout = parse(v);
    // The returns and the other controls' tracks are not strips' tracks;
    // each as its LOM target.
    assert_eq!(
        layout.strip_tracks(),
        vec![
            (
                "band".to_string(),
                "live_set tracks[name=Klavir #]".to_string()
            ),
            (
                "band".to_string(),
                "live_set tracks[name=Podklady #]".to_string()
            ),
            ("master".to_string(), "live_set tracks 4".to_string()),
        ]
    );
}

#[test]
fn the_stage_aut_binding_is_the_first_stage_control_with_aut() {
    let layout = parse(sample());
    assert_eq!(
        layout.stage_aut_binding().unwrap().target().unwrap(),
        "live_set tracks[name=Mics Stage #]"
    );
    // A stage control without aut is skipped; one in a sub-page counts.
    let mut v = sample();
    v["pages"][1]["rail"][0]["aut"] = json!(false);
    foh_row(&mut v, 0)[0]["pages"][1]["sections"] = json!([{"kind": "group", "controls": [
        {"kind": "stage", "binding": track("Sub stage"), "aut": true}]}]);
    assert_eq!(
        parse(v).stage_aut_binding().unwrap().target().unwrap(),
        "live_set tracks[name=Sub stage]"
    );
    // Then the global controls.
    let mut v = sample();
    v["pages"][1]["rail"][0]["aut"] = json!(false);
    v["global"] = json!([{"kind": "stage", "binding": track("Global stage"), "aut": true}]);
    assert_eq!(
        parse(v).stage_aut_binding().unwrap().target().unwrap(),
        "live_set tracks[name=Global stage]"
    );
    let mut v = sample();
    v["pages"][1]["rail"][0]["aut"] = json!(false);
    assert_eq!(parse(v).stage_aut_binding(), None);
}

#[test]
fn the_stage_aut_ctrl_is_the_id_its_binding_names() {
    assert_eq!(parse(sample()).stage_aut_ctrl(), None, "a track by name");
    let mut v = sample();
    v["pages"][1]["rail"][0]["binding"] =
        json!({"instance": "band", "anchor": {"kind": "ctrl", "id": "stage"}});
    assert_eq!(parse(v).stage_aut_ctrl(), Some(CtrlId::Stage));
    let mut v = sample();
    v["pages"][1]["rail"][0]["aut"] = json!(false);
    assert_eq!(parse(v).stage_aut_ctrl(), None, "no STAGE AUT");
}

/// The TouchOSC import tool's output for its synthetic fixtures
/// (`tools/import-tosc/fixtures/expected-layout.json`, which the tool's own
/// tests compare with its import) is a layout this schema reads and accepts.
#[test]
fn imported_layout_parses_and_validates() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tools/import-tosc/fixtures/expected-layout.json"
    );
    let text = std::fs::read_to_string(path).expect("the import tool's fixture output");
    let layout: Layout = serde_json::from_str(&text).expect("it parses");
    assert_eq!(layout.validate(), vec![]);
    let titles: Vec<&str> = layout.pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(titles, vec!["Cue", "FOH"], "no Conf page (#58)");
    assert_eq!(layout.default_page, layout.pages[1].id);
    let pager = layout.pages[1].pager().expect("the nested pager");
    let sub: Vec<&str> = pager.pages.iter().map(|p| p.title.as_str()).collect();
    assert_eq!(sub, vec!["STAGE", "OTHERS"]);
    assert!(!layout.pages[1].rail.is_empty());
    assert_eq!(
        layout.stage_aut_binding().unwrap().target().unwrap(),
        "live_set tracks[name=Mics Stage #]"
    );
    let global: Vec<&str> = layout
        .global
        .iter()
        .map(|c| match c {
            Control::Alert { .. } => "alert",
            _ => "other",
        })
        .collect();
    assert_eq!(global, vec!["alert"]);
    let targets: Vec<String> = layout
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert!(targets.contains(
        &"live_set tracks[name=Vocal 1 repro#] devices[name=Vox Chain] chains[name=Main] devices[name=Latencies] parameters 1"
            .to_string()
    ));
    // Re-serialised, it reads back the same.
    let again: Layout = serde_json::from_value(serde_json::to_value(&layout).unwrap()).unwrap();
    assert_eq!(again, layout);
}

/// The meter source switch (spec X2, #5): absent is `level` (TouchOSC
/// parity), `lr` names the two bars, anything else does not parse.
#[test]
fn the_meter_source_is_level_unless_lr_is_named() {
    let layout = parse(sample());
    assert_eq!(layout.config.meter_source, None);
    assert_eq!(MeterSource::default(), MeterSource::Level);
    let mut v = sample();
    v["config"]["meter_source"] = json!("lr");
    let layout = parse(v);
    assert_eq!(layout.config.meter_source, Some(MeterSource::Lr));
    assert_eq!(
        serde_json::to_value(&layout.config).unwrap()["meter_source"],
        json!("lr")
    );
    let mut v = sample();
    v["config"]["meter_source"] = json!("level");
    assert_eq!(parse(v).config.meter_source, Some(MeterSource::Level));
    let mut v = sample();
    v["config"]["meter_source"] = json!("stereo");
    assert!(serde_json::from_value::<Layout>(v).is_err());
    let absent = serde_json::to_value(&parse(sample()).config).unwrap();
    assert!(absent.get("meter_source").is_none(), "{absent}");
}

/// The fader law switch (#63): absent is Live's own law, `touchosc` names
/// TouchOSC's, anything else does not parse.
#[test]
fn the_fader_law_is_lives_unless_touchosc_is_named() {
    let layout = parse(sample());
    assert_eq!(layout.config.fader_law, None);
    assert_eq!(FaderLaw::default(), FaderLaw::Live);
    let mut v = sample();
    v["config"]["fader_law"] = json!("touchosc");
    let layout = parse(v);
    assert_eq!(layout.config.fader_law, Some(FaderLaw::Touchosc));
    assert_eq!(
        serde_json::to_value(&layout.config).unwrap()["fader_law"],
        json!("touchosc")
    );
    let mut v = sample();
    v["config"]["fader_law"] = json!("live");
    assert_eq!(parse(v).config.fader_law, Some(FaderLaw::Live));
    let mut v = sample();
    v["config"]["fader_law"] = json!("console");
    assert!(serde_json::from_value::<Layout>(v).is_err());
    let absent = serde_json::to_value(&parse(sample()).config).unwrap();
    assert!(absent.get("fader_law").is_none(), "{absent}");
}

/// The idle settings (#51): absent is off and stays off the wire; set, they
/// round-trip as numbers, and a non-number does not parse.
#[test]
fn the_idle_settings_are_off_unless_named() {
    let layout = parse(sample());
    assert_eq!(layout.config.idle_after_s, None);
    assert_eq!(layout.config.idle_meter_ms, None);
    let absent = serde_json::to_value(&layout.config).unwrap();
    assert!(absent.get("idle_after_s").is_none(), "{absent}");
    assert!(absent.get("idle_meter_ms").is_none(), "{absent}");
    let mut v = sample();
    v["config"]["idle_after_s"] = json!(120);
    v["config"]["idle_meter_ms"] = json!(500);
    let layout = parse(v);
    assert_eq!(layout.config.idle_after_s, Some(120));
    assert_eq!(layout.config.idle_meter_ms, Some(500));
    assert_eq!(
        serde_json::to_value(&layout.config).unwrap(),
        json!({"fader_shaping": true, "idle_after_s": 120, "idle_meter_ms": 500})
    );
    let mut v = sample();
    v["config"]["idle_after_s"] = json!("soon");
    assert!(serde_json::from_value::<Layout>(v).is_err());
}

#[test]
fn marker_fields_round_trip_and_stay_out_when_unset() {
    let mut v = sample();
    foh_row(&mut v, 1)[0]["tags"] = json!("MASTER_A");
    foh_row(&mut v, 1)[0]["controls"][0]["label"] = json!("Hall big");
    foh_row(&mut v, 1)[0]["controls"][0]["mark"] = json!("conflict");
    v["pages"][0]["view"] = json!(true);
    let layout = parse(v.clone());
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(serde_json::to_value(&layout).unwrap(), v);
    let Section::Group(group) = &layout.pages[1].rows[1].sections[0] else {
        panic!("a group")
    };
    assert_eq!(group.tags.as_deref(), Some("MASTER_A"));
    let Control::Strip(strip) = &group.controls[0] else {
        panic!("a strip")
    };
    assert_eq!(strip.label.as_deref(), Some("Hall big"));
    assert_eq!(strip.mark, Some(StripMark::Conflict));
    assert!(layout.pages[0].view);
    assert!(!layout.pages[1].view);
    // Unset: nothing written.
    let plain = parse(sample());
    let written = serde_json::to_value(&plain).unwrap();
    assert_eq!(written, sample());
    assert_eq!(
        serde_json::to_value(StripMark::Problem).unwrap(),
        json!("problem")
    );
}

#[test]
fn a_linked_mute_round_trips_lists_its_tracks_after_its_own_and_is_checked() {
    // #127: a strip's linked mute writes its own track and each link's.
    let link = |anchor: Value| json!({"instance": "band", "anchor": anchor});
    let mut v = sample();
    foh_row(&mut v, 1)[0]["controls"][0]["mute_links"] = json!([
        link(json!({"kind": "track_at", "index": 4})),
        link(json!({"kind": "return_at", "index": 0}))
    ]);
    let layout = parse(v.clone());
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(serde_json::to_value(&layout).unwrap(), v);
    let Section::Group(group) = &layout.pages[1].rows[1].sections[0] else {
        panic!("a group")
    };
    let targets: Vec<String> = group.controls[0]
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert_eq!(
        targets,
        [
            "live_set return_tracks[name=A-Rev]",
            "live_set tracks 4",
            "live_set return_tracks 0"
        ]
    );
    let Control::Strip(strip) = &group.controls[0] else {
        panic!("a strip")
    };
    assert_eq!(strip.mute_links[1].anchor, Anchor::ReturnAt { index: 0 });
    // The layout's bindings hold them, in the strip's place.
    let all: Vec<String> = layout
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert_eq!(all[6..9], targets[..]);
    // A link is a binding like any: checked where it stands.
    let mut bad = v;
    foh_row(&mut bad, 1)[0]["controls"][0]["mute_links"][1]["instance"] = json!("");
    assert_eq!(
        errors(bad),
        vec![
            "pages[1].rows[1].sections[0].controls[0].mute_links[1]: binding without an instance"
                .to_string()
        ]
    );
    // None: nothing written (the sample has none).
    let mut plain = serde_json::to_value(parse(sample())).unwrap();
    assert_eq!(
        foh_row(&mut plain, 1)[0]["controls"][0].get("mute_links"),
        None
    );
}

#[test]
fn a_bad_tag_group_an_empty_label_or_a_view_as_default_page_is_refused() {
    let mut v = sample();
    foh_row(&mut v, 1)[0]["tags"] = json!("Vocals");
    foh_row(&mut v, 1)[0]["controls"][0]["label"] = json!("  ");
    assert_eq!(
        errors(v),
        vec![
            r#"pages[1].rows[1].sections[0].tags: "Vocals" is not a tag group name"#.to_string(),
            "pages[1].rows[1].sections[0].controls[0].label: an empty label".to_string(),
        ]
    );
    let mut v = sample();
    v["pages"][1]["view"] = json!(true);
    assert_eq!(
        errors(v),
        vec![r#"default_page: "foh" is not a page"#.to_string()]
    );
}

#[test]
fn the_label_is_the_first_word_without_the_return_prefix() {
    assert_eq!(strip_label("B-Main repro #"), "Main");
    assert_eq!(strip_label("Vocal 1 repro#"), "Vocal");
    assert_eq!(strip_label("A-Reverb #"), "Reverb");
    assert_eq!(strip_label("Hand1 #"), "Hand1");
    assert_eq!(strip_label("TechAlert #"), "TechAlert");
    assert_eq!(strip_label("  Keys 1"), "Keys");
}

#[test]
fn only_a_letter_and_a_hyphen_is_a_prefix() {
    assert_eq!(strip_label("1-Mic"), "1-Mic");
    assert_eq!(strip_label("AB-Mic x"), "AB-Mic");
    assert_eq!(strip_label("-Mic"), "-Mic");
    assert_eq!(strip_label("Č-Mic"), "Mic");
    assert_eq!(strip_label("B-"), "");
    assert_eq!(strip_label("B"), "B");
    assert_eq!(strip_label(""), "");
}

#[test]
fn the_reverb_faders_are_the_placed_reverb_strips_each_track_once_in_lives_order() {
    let strip = |index: u32, ret: bool, label: &str, reverb: bool| {
        json!({"kind": "strip",
        "binding": {"instance": "band", "anchor": if ret { json!({"kind": "return_at", "index": index}) } else { json!({"kind": "track_at", "index": index}) }},
        "strip_kind": if ret { "return" } else { "standard" }, "label": label, "reverb": reverb})
    };
    let layout = parse(json!({"schema": 2, "default_page": "p", "pages": [
        {"id": "p", "title": "P", "rail": [{"kind": "reverb", "label": "REVERB"}], "rows": [{"sections": [
            {"kind": "group", "id": "fx", "controls": [strip(0, true, "Rev Ret", true), strip(5, false, "Rev PA", true), strip(4, false, "Rev ST", true), strip(6, false, "Vox 1", false)]}]}]},
        {"id": "view-FX", "title": "FX", "view": true, "rows": [{"sections": [
            {"kind": "group", "id": "view-fx", "controls": [strip(4, false, "Rev ST", true)]}]}]}]}));
    assert!(layout.validate().is_empty(), "{:?}", layout.validate());
    let faders = layout.reverb_faders();
    let got: Vec<(&str, &str)> = faders
        .iter()
        .map(|f| (f.label.as_str(), f.target.as_str()))
        .collect();
    assert_eq!(
        got,
        vec![
            ("Rev ST", "live_set tracks 4 mixer_device volume"),
            ("Rev PA", "live_set tracks 5 mixer_device volume"),
            ("Rev Ret", "live_set return_tracks 0 mixer_device volume"),
        ]
    );
    assert!(faders.iter().all(|f| f.instance == "band"));
    assert!(
        parse(json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P"}]}))
            .reverb_faders()
            .is_empty()
    );
}

#[test]
fn a_reverb_control_parses_and_binds_nothing() {
    let control: Control =
        serde_json::from_value(json!({"kind": "reverb", "label": "REVERB"})).unwrap();
    assert_eq!(
        control,
        Control::Reverb {
            label: Some("REVERB".into())
        }
    );
    assert!(control.bindings().is_empty());
    assert_eq!(
        serde_json::to_value(Control::Reverb { label: None }).unwrap(),
        json!({"kind": "reverb"})
    );
}

/// A page whose one group holds `controls`.
fn page_of(controls: Vec<Value>) -> Layout {
    parse(
        json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rows": [{"sections": [{"kind": "group", "id": "g", "controls": controls}]}]}]}),
    )
}

#[test]
fn a_linked_param_fader_parses_without_targets_and_validates_its_link() {
    let fader = |link: Value| json!({"kind": "param_fader", "label": "Podklady All", "link": link});
    let ok = page_of(vec![fader(json!({"instance": "band", "id": "PODKLADY"}))]);
    assert_eq!(ok.validate(), vec![]);
    assert_eq!(
        ok.linked_faders(),
        vec![(
            LinkId {
                instance: "band".into(),
                id: "PODKLADY".into()
            },
            "Podklady All".to_string()
        )]
    );
    assert!(
        ok.bindings().is_empty(),
        "a frame's linked fader names no track"
    );
    let errors = |l: &Layout| {
        l.validate()
            .into_iter()
            .map(|e| (e.at, e.message))
            .collect::<Vec<_>>()
    };
    let at = "pages[0].rows[0].sections[0].controls[0]";
    assert_eq!(
        errors(&page_of(vec![fader(
            json!({"instance": "", "id": "podklady"})
        )])),
        vec![
            (
                format!("{at}.link"),
                "a link without an instance".to_string()
            ),
            (
                format!("{at}.link"),
                "\"podklady\" is not an id".to_string()
            ),
        ]
    );
    assert_eq!(
        errors(&page_of(vec![
            json!({"kind": "param_fader", "label": "OWN"})
        ])),
        vec![(at.to_string(), "no targets".to_string())]
    );
    let control: Control =
        serde_json::from_value(fader(json!({"instance": "band", "id": "P"}))).unwrap();
    assert_eq!(
        serde_json::to_value(&control).unwrap(),
        json!({"kind": "param_fader", "label": "Podklady All", "link": {"instance": "band", "id": "P"}})
    );
}

#[test]
fn the_fader_leaders_are_the_placed_strips_with_a_link_each_once() {
    let strip = |index: u32, id: Option<&str>| {
        let mut s = json!({"kind": "strip", "binding": {"instance": "band", "anchor": {"kind": "track_at", "index": index}},
            "strip_kind": "standard", "label": format!("S{index}")});
        if let Some(id) = id {
            s["fader_link"] = json!({"id": id, "partners": [{"binding": {"instance": "band", "anchor": {"kind": "track_at", "index": 9}}, "label": "#10"}]});
        }
        s
    };
    let layout = parse(json!({"schema": 2, "default_page": "p", "pages": [
        {"id": "p", "title": "P", "rows": [{"sections": [{"kind": "group", "id": "g", "controls": [strip(5, Some("VOX1")), strip(4, None), strip(3, Some("REV"))]}]}]},
        {"id": "view-X", "title": "X", "view": true, "rows": [{"sections": [{"kind": "group", "id": "v", "controls": [strip(3, Some("REV"))]}]}]}]}));
    assert_eq!(layout.validate(), vec![]);
    let link = |id: &str| LinkId {
        instance: "band".into(),
        id: id.into(),
    };
    assert_eq!(layout.fader_leaders(), vec![link("REV"), link("VOX1")]);
    assert_eq!(
        layout.bindings().len(),
        7,
        "each leader's partners after its binding"
    );
    let bad = page_of(vec![{
        let mut s = strip(3, Some("rev"));
        s["fader_link"]["partners"][0]["binding"]["instance"] = json!("");
        s
    }]);
    assert_eq!(
        bad.validate()
            .into_iter()
            .map(|e| e.message)
            .collect::<Vec<_>>(),
        ["\"rev\" is not an id", "binding without an instance"]
    );
}

/// An autotune target of track `index` (#104), `on`/`off` its macro's values.
fn autotune_target(index: u32, on: u8, off: u8) -> Value {
    json!({"binding": {"instance": "band", "anchor": {"kind": "track_at", "index": index}},
           "label": format!("#{}", index + 1), "on": on, "off": off})
}

/// A page whose rail holds one autotune control with `targets`.
fn autotune_rail(targets: Vec<Value>) -> Value {
    json!({"schema": 2, "default_page": "p", "pages": [{"id": "p", "title": "P",
        "rail": [{"kind": "autotune", "label": "AUTOTUNE", "targets": targets}]}]})
}

#[test]
fn an_autotune_control_parses_and_binds_its_tracks() {
    let control: Control =
        serde_json::from_value(json!({"kind": "autotune", "label": "AUTOTUNE"})).unwrap();
    assert_eq!(
        control,
        Control::Autotune {
            label: Some("AUTOTUNE".into()),
            targets: Vec::new(),
        }
    );
    assert!(control.bindings().is_empty());
    assert_eq!(
        serde_json::to_value(&control).unwrap(),
        json!({"kind": "autotune", "label": "AUTOTUNE"}),
        "no targets key while it has none"
    );
    assert_eq!(
        serde_json::to_value(Control::Autotune {
            label: None,
            targets: Vec::new(),
        })
        .unwrap(),
        json!({"kind": "autotune"})
    );
    let filled = json!({"kind": "autotune", "targets": [autotune_target(9, 127, 0), autotune_target(3, 0, 127)]});
    let control: Control = serde_json::from_value(filled.clone()).unwrap();
    assert_eq!(serde_json::to_value(&control).unwrap(), filled);
    let targets: Vec<String> = control
        .bindings()
        .iter()
        .map(|b| b.target().unwrap())
        .collect();
    assert_eq!(targets, ["live_set tracks 9", "live_set tracks 3"]);
    let layout = parse(autotune_rail(vec![
        autotune_target(9, 127, 0),
        autotune_target(3, 0, 127),
    ]));
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(layout.bindings().len(), 2);
}

#[test]
fn an_unknown_field_on_an_autotune_control_does_not_parse() {
    let error = serde_json::from_value::<Control>(
        json!({"kind": "autotune", "label": "AUTOTUNE", "press": "toggle"}),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("unknown field"), "{error}");
    let mut target = autotune_target(1, 127, 0);
    target["scale"] = json!("cc_linear");
    let error = serde_json::from_value::<Control>(json!({"kind": "autotune", "targets": [target]}))
        .unwrap_err()
        .to_string();
    assert!(error.contains("unknown field"), "{error}");
}

#[test]
fn an_autotune_target_needs_apart_values_up_to_127() {
    let errors = |targets: Vec<Value>| {
        parse(autotune_rail(targets))
            .validate()
            .into_iter()
            .map(|e| (e.at, e.message))
            .collect::<Vec<_>>()
    };
    let at = "pages[0].rail[0].targets[0]";
    assert_eq!(errors(vec![autotune_target(1, 127, 0)]), vec![]);
    assert_eq!(errors(vec![autotune_target(1, 0, 127)]), vec![]);
    assert_eq!(
        errors(vec![autotune_target(1, 127, 127)]),
        vec![(
            at.to_string(),
            "an autotune target's on and off are equal".to_string()
        )]
    );
    assert_eq!(
        errors(vec![autotune_target(1, 0, 0)]),
        vec![(
            at.to_string(),
            "an autotune target's on and off are equal".to_string()
        )]
    );
    assert_eq!(
        errors(vec![autotune_target(1, 200, 0)]),
        vec![(
            at.to_string(),
            "an autotune target's on 200 or off 0 is past 127".to_string()
        )]
    );
    assert_eq!(
        errors(vec![autotune_target(1, 0, 128)]),
        vec![(
            at.to_string(),
            "an autotune target's on 0 or off 128 is past 127".to_string()
        )]
    );
    let mut nameless = autotune_target(1, 127, 0);
    nameless["binding"]["instance"] = json!("");
    assert_eq!(
        errors(vec![autotune_target(2, 127, 0), nameless]),
        vec![(
            "pages[0].rail[0].targets[1].binding".to_string(),
            "binding without an instance".to_string()
        )]
    );
    assert_eq!(MACRO_MAX, 127);
}

#[test]
fn the_autotune_targets_are_the_first_autotune_controls() {
    let layout = parse(json!({"schema": 2, "default_page": "a", "pages": [
        {"id": "a", "title": "A", "rail": [
            {"kind": "reverb"},
            {"kind": "autotune", "targets": [autotune_target(4, 127, 0), autotune_target(2, 0, 127)]}]},
        {"id": "b", "title": "B", "rail": [
            {"kind": "autotune", "targets": [autotune_target(7, 127, 0)]}]}]}));
    let targets = layout.autotune_targets();
    let got: Vec<(String, u8, u8)> = targets
        .iter()
        .map(|t| (t.binding.target().unwrap(), t.on, t.off))
        .collect();
    assert_eq!(
        got,
        vec![
            ("live_set tracks 4".to_string(), 127, 0),
            ("live_set tracks 2".to_string(), 0, 127),
        ]
    );
    assert_eq!(targets[0].label, "#5");
    let global = parse(
        json!({"schema": 2, "default_page": "a", "pages": [{"id": "a", "title": "A"}],
        "global": [{"kind": "autotune", "targets": [autotune_target(8, 127, 0)]}]}),
    );
    assert_eq!(global.autotune_targets().len(), 1);
    assert!(
        parse(json!({"schema": 2, "default_page": "a", "pages": [{"id": "a", "title": "A"}]}))
            .autotune_targets()
            .is_empty()
    );
}

/// The FOH page's `Podklady #` strip (its first row's second group).
fn podklady_strip(v: &mut Value) -> &mut Value {
    &mut v["pages"][1]["rows"][0]["sections"][1]["controls"][0]
}

fn strip_of(layout: &Layout) -> &Strip {
    let Section::Group(group) = &layout.pages[1].rows[0].sections[1] else {
        panic!("a group")
    };
    match &group.controls[0] {
        Control::Strip(strip) => strip.as_ref(),
        _ => panic!("a strip"),
    }
}

#[test]
fn frame_strip_reads_lufs_field() {
    // #151: an input point with its target, an output point without.
    let mut v = sample();
    podklady_strip(&mut v)["lufs"] = json!({"target": -25});
    let layout = parse(v.clone());
    assert_eq!(layout.validate(), vec![]);
    let spec = strip_of(&layout).lufs.expect("a loudness point");
    assert_eq!(spec, LufsSpec { target: Some(-25) });
    assert_eq!(spec.kind(), LufsKind::In);
    assert_eq!(serde_json::to_value(&layout).unwrap(), v);

    let mut v = sample();
    podklady_strip(&mut v)["lufs"] = json!({});
    let layout = parse(v.clone());
    assert_eq!(layout.validate(), vec![]);
    let spec = strip_of(&layout).lufs.expect("a loudness point");
    assert_eq!(spec, LufsSpec { target: None });
    assert_eq!(spec.kind(), LufsKind::Out);
    assert_eq!(serde_json::to_value(&layout).unwrap(), v);

    // None by default, and left out when written.
    assert_eq!(strip_of(&parse(sample())).lufs, None);
}

#[test]
fn frame_strip_refuses_unknown_lufs_field() {
    let mut v = sample();
    podklady_strip(&mut v)["lufs"] = json!({"goal": 1});
    assert!(serde_json::from_value::<Layout>(v).is_err());
    let mut v = sample();
    podklady_strip(&mut v)["lufs"] = json!({"target": -25.5});
    assert!(serde_json::from_value::<Layout>(v).is_err());
}

#[test]
fn frame_strip_target_out_of_range_is_invalid() {
    for target in [-41, -9, 0, -128, 127] {
        let mut v = sample();
        podklady_strip(&mut v)["lufs"] = json!({"target": target});
        assert_eq!(
            errors(v),
            vec![format!(
                "pages[1].rows[0].sections[1].controls[0].lufs: target {target} is not in -40..=-10"
            )],
            "{target}"
        );
    }
    for target in [-40, -10, -25] {
        let mut v = sample();
        podklady_strip(&mut v)["lufs"] = json!({"target": target});
        assert_eq!(errors(v), Vec::<String>::new(), "{target}");
    }
}

#[test]
fn lufs_targets_are_minus_40_to_minus_10() {
    assert_eq!((LUFS_TARGET_MIN, LUFS_TARGET_MAX), (-40, -10));
    assert!(lufs_target_ok(-40));
    assert!(lufs_target_ok(-10));
    assert!(!lufs_target_ok(-41));
    assert!(!lufs_target_ok(-9));
}

#[test]
fn the_lufs_points_are_the_strips_with_lufs_each_track_once() {
    let strip = |anchor: Value, label: Option<&str>, lufs: Option<Value>| {
        let mut v = json!({"kind": "strip", "binding": {"instance": "band", "anchor": anchor},
            "strip_kind": "standard"});
        if let Some(label) = label {
            v["label"] = json!(label);
        }
        if let Some(lufs) = lufs {
            v["lufs"] = lufs;
        }
        v
    };
    let layout = parse(json!({"schema": 2, "default_page": "p", "pages": [
        {"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "fx", "controls": [
                strip(json!({"kind": "track_at", "index": 3}), Some("Vox 1"), Some(json!({"target": -25}))),
                strip(json!({"kind": "track", "name": "Vocals bus"}), None, Some(json!({}))),
                strip(json!({"kind": "track_at", "index": 4}), Some("Vox 2"), None)]}]}]},
        {"id": "view-FX", "title": "FX", "view": true, "rows": [{"sections": [
            {"kind": "group", "id": "view-fx", "controls": [
                strip(json!({"kind": "track_at", "index": 3}), Some("Vox 1"), Some(json!({"target": -25})))]}]}]}]}));
    assert!(layout.validate().is_empty(), "{:?}", layout.validate());
    assert_eq!(
        layout.lufs_points(),
        vec![
            LufsPoint {
                instance: "band".into(),
                anchor: Anchor::TrackAt { index: 3 },
                target: "live_set tracks 3".into(),
                spec: LufsSpec { target: Some(-25) },
                label: "Vox 1".into(),
                mic: true,
            },
            LufsPoint {
                instance: "band".into(),
                anchor: Anchor::Track {
                    name: "Vocals bus".into()
                },
                target: "live_set tracks[name=Vocals bus]".into(),
                spec: LufsSpec { target: None },
                label: "Vocals".into(),
                mic: false,
            },
        ]
    );
}

#[test]
fn the_review_strips_are_every_strips_track_once_with_its_label_and_kind() {
    let strip = |instance: &str, anchor: Value, kind: &str, label: Option<&str>| {
        let mut v = json!({"kind": "strip", "binding": {"instance": instance, "anchor": anchor},
            "strip_kind": kind});
        if let Some(label) = label {
            v["label"] = json!(label);
        }
        v
    };
    let layout = parse(json!({"schema": 2, "default_page": "p", "pages": [
        {"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "fx", "controls": [
                strip("band", json!({"kind": "track_at", "index": 3}), "standard", Some("Vox 1")),
                strip("band", json!({"kind": "track", "name": "Vocals bus"}), "standard", None),
                strip("master", json!({"kind": "return", "name": "A-Hall long"}), "return", None),
                strip("master", json!({"kind": "track_at", "index": 3}), "standard", None)]}]}]},
        {"id": "view-FX", "title": "FX", "view": true, "rows": [{"sections": [
            {"kind": "group", "id": "view-fx", "controls": [
                strip("band", json!({"kind": "track_at", "index": 3}), "standard", Some("Again"))]}]}]}]}));
    assert!(layout.validate().is_empty(), "{:?}", layout.validate());
    let of =
        |instance: &str, anchor: Anchor, target: &str, label: &str, kind: StripKind| ReviewStrip {
            instance: instance.into(),
            anchor,
            target: target.into(),
            label: label.into(),
            kind,
        };
    let track = |name: &str| Anchor::Track { name: name.into() };
    let with = layout.strips_by_track();
    let labels: Vec<_> = with.iter().map(|(_, s)| s.label.as_deref()).collect();
    assert_eq!(labels, [Some("Vox 1"), None, None, None]);
    assert_eq!(
        layout.review_strips(),
        vec![
            of(
                "band",
                Anchor::TrackAt { index: 3 },
                "live_set tracks 3",
                "Vox 1",
                StripKind::Standard
            ),
            of(
                "band",
                track("Vocals bus"),
                "live_set tracks[name=Vocals bus]",
                "Vocals",
                StripKind::Standard
            ),
            of(
                "master",
                Anchor::Return {
                    name: "A-Hall long".into()
                },
                "live_set return_tracks[name=A-Hall long]",
                "Hall",
                StripKind::Return
            ),
            of(
                "master",
                Anchor::TrackAt { index: 3 },
                "live_set tracks 3",
                "live_set tracks 3",
                StripKind::Standard
            ),
        ]
    );
}

/// A binding of the band that names the `+CTRL` id `id` (#104).
fn ctrl(id: &str) -> Value {
    json!({"instance": "band", "anchor": {"kind": "ctrl", "id": id}})
}

#[test]
fn a_ctrl_id_reads_its_four_names_and_no_other() {
    for (id, name) in [
        (CtrlId::Stage, "stage"),
        (CtrlId::Alert, "alert"),
        (CtrlId::Talkback, "talkback"),
        (CtrlId::Stream, "stream"),
    ] {
        assert_eq!(id.name(), name);
        assert_eq!(CtrlId::parse(name), Some(id));
        assert_eq!(serde_json::to_value(id).unwrap(), json!(name));
    }
    for text in ["", "STAGE", "stage ", "solo", "STREAM"] {
        assert_eq!(CtrlId::parse(text), None, "{text:?}");
    }
}

#[test]
fn a_ctrl_anchor_has_no_target_but_keeps_its_path_checked() {
    let unfilled = |path: Option<&str>| Binding {
        instance: "band".into(),
        anchor: Anchor::Ctrl { id: CtrlId::Stage },
        path: path.map(str::to_string),
    };
    let error = unfilled(None).target().unwrap_err();
    assert_eq!(error.kind, crate::path::UNFILLED);
    assert_eq!(error.detail, "stage");
    assert_eq!(unfilled(Some("[")).target().unwrap_err().kind, "syntax");
}

#[test]
fn stage_alert_and_a_toggle_may_name_a_ctrl_id_and_validate() {
    let mut v = sample();
    v["pages"][1]["rail"][0]["binding"] = ctrl("stage");
    v["global"][0]["binding"] = ctrl("alert");
    v["global"].as_array_mut().unwrap().push(json!({
        "kind": "param_toggle", "label": "TALKBACK", "press": "toggle",
        "targets": [{"binding": ctrl("talkback"), "prop": "mute", "on": 0, "off": 1}]}));
    let layout = parse(v);
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(
        layout.ctrls().into_iter().collect::<Vec<_>>(),
        vec![
            ("band".to_string(), CtrlId::Stage),
            ("band".to_string(), CtrlId::Alert),
            ("band".to_string(), CtrlId::Talkback),
        ]
    );
    assert!(parse(sample()).ctrls().is_empty(), "named tracks name none");
}

#[test]
fn a_ctrl_binding_is_still_checked_for_its_instance_and_path() {
    let mut v = sample();
    v["pages"][1]["rail"][0]["binding"] =
        json!({"instance": "", "anchor": {"kind": "ctrl", "id": "stage"}});
    let errors = parse(v).validate();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert_eq!(errors[0].message, "binding without an instance");
    let mut v = sample();
    v["pages"][1]["rail"][0]["binding"] =
        json!({"instance": "band", "anchor": {"kind": "ctrl", "id": "stage"}, "path": "["});
    let errors = parse(v).validate();
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(errors[0].message.starts_with("path: syntax"), "{errors:?}");
}

#[test]
fn an_unknown_ctrl_id_does_not_parse() {
    let mut v = sample();
    v["pages"][1]["rail"][0]["binding"] = ctrl("solo");
    let error = serde_json::from_value::<Layout>(v).unwrap_err().to_string();
    assert!(error.contains("unknown variant"), "{error}");
}

/// A `lufs_readout` (#184): `STREAM LUFS` of the Live set `mbc` by track
/// index, target -14.
fn readout(anchor: Value) -> Value {
    json!({"kind": "lufs_readout", "label": "STREAM LUFS", "target": -14,
           "binding": {"instance": "mbc", "anchor": anchor}})
}

/// A one-page layout with `controls` in a group and `global` at the foot.
fn with_readouts(controls: Vec<Value>, global: Vec<Value>) -> Value {
    json!({"schema": 2, "default_page": "p", "pages": [
        {"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "g", "controls": controls}]}]}],
        "global": global})
}

#[test]
fn a_readout_in_global_is_a_lufs_point() {
    let layout = parse(with_readouts(
        vec![],
        vec![readout(json!({"kind": "track_at", "index": 11}))],
    ));
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(
        layout.lufs_points(),
        vec![LufsPoint {
            instance: "mbc".into(),
            anchor: Anchor::TrackAt { index: 11 },
            target: "live_set tracks 11".into(),
            spec: LufsSpec { target: Some(-14) },
            label: "STREAM LUFS".into(),
            mic: false,
        }]
    );
    assert_eq!(readouts(&layout), vec![&layout.global[0]]);
    assert_eq!(
        layout.global[0].bindings()[0].target().as_deref(),
        Ok("live_set tracks 11")
    );
}

#[test]
fn a_readout_outside_global_is_refused() {
    let v = with_readouts(
        vec![readout(json!({"kind": "track_at", "index": 11}))],
        vec![],
    );
    assert_eq!(
        errors(v),
        vec!["pages[0].rows[0].sections[0].controls[0]: lufs_readout only in global"]
    );
    let mut v = sample();
    v["pages"][1]["rail"]
        .as_array_mut()
        .unwrap()
        .push(readout(json!({"kind": "track_at", "index": 1})));
    assert_eq!(
        errors(v),
        vec!["pages[1].rail[3]: lufs_readout only in global"]
    );
    assert!(readouts(&parse(sample())).is_empty());
}

#[test]
fn a_readouts_label_and_target_are_checked() {
    let with = |label: &str, target: i64| {
        let mut r = readout(json!({"kind": "track_at", "index": 1}));
        r["label"] = json!(label);
        r["target"] = json!(target);
        errors(with_readouts(vec![], vec![r]))
    };
    assert_eq!(with("S", -14), Vec::<String>::new());
    assert_eq!(with("STREAM LUFS 0123", -14), Vec::<String>::new());
    assert_eq!(with("STREAM LUFS ČŠŽÝ", -40), Vec::<String>::new());
    assert_eq!(
        with("STREAM LUFS 01234", -10),
        vec!["global[0].label: 17 characters, not 1 to 16".to_string()]
    );
    assert_eq!(
        with("", -14),
        vec!["global[0].label: 0 characters, not 1 to 16".to_string()]
    );
    for target in [-41, -9] {
        assert_eq!(
            with("STREAM LUFS", target),
            vec![format!(
                "global[0].target: target {target} is not in -40..=-10"
            )]
        );
    }
    let mut r = readout(json!({"kind": "track_at", "index": 1}));
    r["binding"]["instance"] = json!("");
    assert_eq!(
        errors(with_readouts(vec![], vec![r])),
        vec!["global[0].binding: binding without an instance"]
    );
    let mut r = readout(json!({"kind": "track_at", "index": 1}));
    r["extra"] = json!(1);
    assert!(serde_json::from_value::<Layout>(with_readouts(vec![], vec![r])).is_err());
}

#[test]
fn a_readout_and_a_strip_on_one_track_share_one_point() {
    // Review Focus 5: the strip's spec and label win, whatever comes first.
    let strip = json!({"kind": "strip", "strip_kind": "standard", "label": "Stream",
        "binding": {"instance": "mbc", "anchor": {"kind": "track_at", "index": 11}}, "lufs": {}});
    let layout = parse(with_readouts(
        vec![strip],
        vec![readout(json!({"kind": "track_at", "index": 11}))],
    ));
    let one = vec![LufsPoint {
        instance: "mbc".into(),
        anchor: Anchor::TrackAt { index: 11 },
        target: "live_set tracks 11".into(),
        spec: LufsSpec { target: None },
        label: "Stream".into(),
        mic: false,
    }];
    assert_eq!(layout.lufs_points(), one);
    // The same track by name: one canonical target, one point.
    let strip = json!({"kind": "strip", "strip_kind": "standard",
        "binding": {"instance": "mbc", "anchor": {"kind": "track", "name": "Stream"}}, "lufs": {"target": -20}});
    let layout = parse(with_readouts(
        vec![strip],
        vec![readout(json!({"kind": "track", "name": "Stream"}))],
    ));
    let points = layout.lufs_points();
    assert_eq!(points.len(), 1);
    assert_eq!(points[0].spec, LufsSpec { target: Some(-20) });
    assert_eq!(points[0].label, "Stream");
    assert!(points[0].mic, "a strip's input point is a mic's (#319)");
    // Another track, or another Live set: a point of its own.
    let strip = json!({"kind": "strip", "strip_kind": "standard", "label": "Hand 1",
        "binding": {"instance": "band", "anchor": {"kind": "track_at", "index": 11}}, "lufs": {}});
    let layout = parse(with_readouts(
        vec![strip],
        vec![readout(json!({"kind": "track_at", "index": 11}))],
    ));
    assert_eq!(
        layout
            .lufs_points()
            .into_iter()
            .map(|p| (p.instance, p.label))
            .collect::<Vec<_>>(),
        [
            ("band".into(), "Hand 1".into()),
            ("mbc".into(), "STREAM LUFS".into())
        ]
    );
}

#[test]
fn an_unfilled_readout_is_no_point_yet() {
    let layout = parse(with_readouts(
        vec![],
        vec![readout(json!({"kind": "ctrl", "id": "stream"}))],
    ));
    assert_eq!(layout.validate(), vec![]);
    assert_eq!(layout.lufs_points(), vec![]);
    assert_eq!(readouts(&layout).len(), 1);
}

/// The path of a mixer's strip (#379) is the one its value goes by on every
/// way through the hub, whatever its id holds.
#[test]
fn a_mixers_strip_has_one_path() {
    assert_eq!(strip_path("strip:vox"), "live_set strips[name=strip:vox]");
    assert!(is_strip_path(&strip_path("strip:vox")));
    assert!(!is_strip_path("live_set tracks[name=strips]"));
    for id in ["strip:vox", "a]b", "a\\b", "with a space", "+1"] {
        let path = strip_path(id);
        assert_eq!(crate::path::canonical_target(&path), path, "{id}");
    }
}
