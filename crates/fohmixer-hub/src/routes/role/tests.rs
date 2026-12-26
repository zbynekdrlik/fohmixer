use fohmixer_proto::client::HubStatus;
use fohmixer_proto::roles::Role;

use super::*;

#[test]
fn every_api_route_has_a_role_decision() {
    for path in API_PATHS {
        assert!(route_role(path).is_some(), "{path}");
    }
    assert_eq!(route_role("/api/nothing"), None);
    assert_eq!(route_role("/api/version"), Some(RouteAccess::Open));
    for path in [LOGIN, LOGOUT, SESSION, "/api/auth"] {
        assert_eq!(route_role(path), Some(RouteAccess::Open), "{path}");
    }
    assert_eq!(route_role("/api/client-error"), Some(RouteAccess::Open));
    assert_eq!(route_role("/api/client-report"), Some(RouteAccess::Open));
    assert_eq!(route_role("/api/layout"), Some(RouteAccess::AnyRole));
    assert_eq!(route_role("/api/status"), Some(RouteAccess::AnyRole));
    assert_eq!(route_role("/ws"), Some(RouteAccess::AnyRole));
    assert_eq!(route_role("/ws/audio"), Some(RouteAccess::AnyRole));
    // #219: the handler checks the point's Live set.
    assert_eq!(route_role("/api/lufs/history"), Some(RouteAccess::AnyRole));
    assert_eq!(route_role("/api/lufs/days"), Some(RouteAccess::AnyRole));
    // #291: a logged-in page's uses; the summary is the engineer's.
    assert_eq!(route_role("/api/ui-usage"), Some(RouteAccess::AnyRole));
    for path in [
        "/api/markers/migration",
        "/api/eq/picture",
        "/api/songmap",
        "/api/ui-usage/summary",
    ] {
        assert_eq!(route_role(path), Some(RouteAccess::EngineerOnly), "{path}");
    }
    // #207: the automation token, checked by the handler.
    assert_eq!(route_role("/api/scene"), Some(RouteAccess::Automation));
    // #267: the stream proof, the same token.
    assert_eq!(
        route_role("/api/mbc/stream-proof"),
        Some(RouteAccess::Automation)
    );
    // #264: the Listen devices' select route is gone (the hub pushes the
    // select in its poll): a request there is refused, no decision.
    assert_eq!(route_role("/api/listen/select"), None);
}

#[test]
fn only_an_mbc_login_on_an_engineer_route_or_a_route_without_a_decision_is_refused() {
    for role in [None, Some(Role::Engineer), Some(Role::Mbc)] {
        assert!(!refused(Some(RouteAccess::Open), role), "{role:?}");
        assert!(!refused(Some(RouteAccess::AnyRole), role), "{role:?}");
        assert!(!refused(Some(RouteAccess::Automation), role), "{role:?}");
        assert!(refused(None, role), "{role:?}");
    }
    assert!(refused(Some(RouteAccess::EngineerOnly), Some(Role::Mbc)));
    assert!(!refused(
        Some(RouteAccess::EngineerOnly),
        Some(Role::Engineer)
    ));
    // No login: the handler's own 401.
    assert!(!refused(Some(RouteAccess::EngineerOnly), None));
}

#[test]
fn the_mbc_status_holds_its_live_set_only() {
    let mut status: HubStatus = serde_json::from_value(serde_json::json!({
        "instances": [], "layout": {"rev": 7, "error": "e", "unresolved": [
            {"instance": "band", "target": "t", "error": "x"},
            {"instance": "mbc", "target": "u", "error": "y"}]},
        "stage_aut": {"on": true, "writes": 3}, "clients": 4,
        "scenes": {"on": true, "strips": 3, "unknown": 1, "known": 4, "last": "intro",
                   "glides": 2, "writes": 9},
        "stream_proof": {"automation": true, "read_only": true},
        "login": {"pins": ["engineer"], "error": "why"},
    }))
    .unwrap();
    for name in ["band", "mbc", "master"] {
        status.instances.push(
            serde_json::from_value(serde_json::json!({
                "name": name, "port": 1, "online": true, "busy": false,
                "set_name": "s", "live_version": "v", "script_version": "w",
                "main_tick_age_ms": null, "subscriptions": 2, "listeners": 2,
                "connect_failures": 0, "last_error": null}))
            .unwrap(),
        );
    }
    assert_eq!(status_for(Role::Engineer, status.clone()), status);
    let mbc = status_for(Role::Mbc, status);
    assert_eq!(mbc.instances.len(), 1);
    assert_eq!(mbc.instances[0].name, "mbc");
    assert_eq!(mbc.layout.rev, 7);
    assert_eq!(mbc.layout.error, None);
    assert_eq!(mbc.layout.unresolved.len(), 1);
    assert_eq!(mbc.layout.unresolved[0].target, "u");
    assert!(!mbc.stage_aut.on);
    assert_eq!(mbc.stage_aut.writes, 0);
    assert_eq!(mbc.clients, 0);
    // #207: whether the hub takes scenes, nothing of the FOH side's rules.
    assert_eq!(
        mbc.scenes,
        fohmixer_proto::client::ScenesStatus {
            on: true,
            strips: 0,
            unknown: 0,
            error: None,
            known: 0,
            last: None,
            glides: 0,
            writes: 0,
        }
    );
    // #321: whose PINs are set is the engineer's to see.
    assert_eq!(mbc.login, Default::default());
    // #274: which tokens the stream proof takes are set, never a value.
    assert_eq!(
        mbc.stream_proof,
        fohmixer_proto::client::StreamProofStatus {
            automation: true,
            read_only: true,
        }
    );
}
