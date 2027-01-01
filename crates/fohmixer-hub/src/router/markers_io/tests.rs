//! The router's part of the remembered markers (#178).

use std::sync::Arc;

use serde_json::json;

use super::super::RouterMsg;
use super::super::markers;
use super::super::tests::{next_of, offline_router};
use crate::layout::LayoutStore;
use crate::live::client::LiveEvent;

fn vox_of(instance: &str, strip: Option<String>) -> fohmixer_proto::markers::Found {
    fohmixer_proto::markers::Found {
        instance: instance.into(),
        kind: fohmixer_proto::markers::TrackKind::Track,
        index: 3,
        name: r#""Vox" +G:A"#.into(),
        tuners: 1,
        strip,
    }
}

/// The store of `dir` at a hub's start: a layout with the group of `vox`,
/// and `vox` remembered.
fn remembering(dir: &std::path::Path, vox: &fohmixer_proto::markers::Found) -> Arc<LayoutStore> {
    let layout = json!({
        "schema": 2,
        "default_page": "p",
        "pages": [{"id": "p", "title": "P", "rows": [{"sections": [
            {"kind": "group", "id": "g", "tags": "A"}]}]}]
    });
    for (name, content) in [
        ("layout.json", layout),
        (crate::layout::MARKERS_FILE, json!([vox])),
    ] {
        std::fs::write(dir.join(name), content.to_string()).unwrap();
    }
    Arc::new(crate::layout::store_in(
        dir,
        std::path::Path::new("layout.json"),
        vec![vox.instance.clone()],
    ))
}

#[tokio::test]
async fn a_live_not_read_since_the_start_keeps_the_markers_the_store_remembered() {
    // #178: the hub started while the Live was down. The keeper's set
    // (nothing of the band, never read) leaves the band's remembered
    // strip served.
    let dir = tempfile::tempdir().unwrap();
    let vox = vox_of("band", None);
    let store = remembering(dir.path(), &vox);
    assert_eq!(store.poll(), Some(1));
    let (router, mut rx, _records) = offline_router(dir.path());
    let mut router = router.with_layout(Arc::clone(&store));
    assert!(!router.markers.has_read("band"));
    router.markers_found(Vec::new());
    let settle = next_of(&mut rx, "the quiet time", |m| {
        matches!(m, RouterMsg::MarkersSettle { .. })
    })
    .await;
    router.handle(settle);
    assert_eq!(store.markers(), vec![vox]);
    assert_eq!(store.markers_status().found, 1);
    // The band Live answers its first whole read with no Tuner (its set
    // changed while the hub was down): the keeper's markers stay as
    // they were (none), yet the remembered strip goes.
    router.handle(RouterMsg::MarkersRetry {
        instance: "band".into(),
    });
    let read = next_of(&mut rx, "the read", |m| {
        matches!(m, RouterMsg::MarkersRead { .. })
    })
    .await;
    let RouterMsg::MarkersRead { seq, step, .. } = read else {
        unreachable!()
    };
    router.handle(RouterMsg::MarkersRead {
        instance: "band".into(),
        seq,
        step,
        outcome: Ok(Vec::new()),
    });
    assert!(router.markers.has_read("band"));
    let settle = next_of(&mut rx, "the quiet time", |m| {
        matches!(m, RouterMsg::MarkersSettle { .. })
    })
    .await;
    router.handle(settle);
    assert_eq!(store.markers(), Vec::new());
    assert_eq!(store.markers_status().found, 0);
    // Later reads that change nothing hand the store nothing.
    router.handle(RouterMsg::MarkersRetry {
        instance: "band".into(),
    });
    let read = next_of(&mut rx, "the read", |m| {
        matches!(m, RouterMsg::MarkersRead { .. })
    })
    .await;
    let RouterMsg::MarkersRead { seq, step, .. } = read else {
        unreachable!()
    };
    router.handle(RouterMsg::MarkersRead {
        instance: "band".into(),
        seq,
        step,
        outcome: Ok(Vec::new()),
    });
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(markers::SETTLE_MS + 200),
            async {
                loop {
                    if let Some(RouterMsg::MarkersSettle { .. }) = rx.recv().await {
                        return;
                    }
                }
            }
        )
        .await
        .is_err(),
        "no quiet time for a read that changed nothing"
    );
}

#[tokio::test]
async fn a_mixer_without_a_strip_for_us_drops_the_ones_remembered() {
    let dir = tempfile::tempdir().unwrap();
    let vox = vox_of("mbc", Some("strip:vox".into()));
    let store = remembering(dir.path(), &vox);
    assert_eq!(store.poll(), Some(1));
    let (router, mut rx, _records) = offline_router(dir.path());
    let mut router = router.with_layout(Arc::clone(&store));
    router.markers.set_mixers(["mbc".to_string()]);
    assert_eq!(store.markers(), vec![vox]);
    // The hub's first word of it: a list with nothing in it, which is no
    // news to the keeper.
    router.handle(RouterMsg::Live {
        instance: "mbc".into(),
        event: LiveEvent::Strips(Vec::new()),
    });
    let settle = next_of(&mut rx, "the quiet time", |m| {
        matches!(m, RouterMsg::MarkersSettle { .. })
    })
    .await;
    router.handle(settle);
    assert_eq!(store.markers(), Vec::new());
}
