use super::*;
use wstack_look::finger::Shaper;

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-12
}

#[track_caller]
fn assert_close(a: f64, b: f64) {
    assert!(close(a, b), "{a} != {b}");
}

#[test]
fn the_law_puts_minus_six_db_at_half_travel() {
    // Spec F8: v = p^0.515 and its inverse.
    assert_close(to_live(0.5), 0.6997929327975979);
    assert_close(to_pos(0.85), 0.7293724756757368);
    assert_close(to_live(0.25), 0.4897101487934634);
    assert_close(to_pos(0.5), 0.2603009400817625);
    assert_close(to_pos(to_live(0.3)), 0.3);
    for (p, v) in [(0.0, 0.0), (-0.5, 0.0), (1.0, 1.0), (1.5, 1.0)] {
        assert_eq!(to_live(p), v, "to_live({p})");
        assert_eq!(to_pos(p), v, "to_pos({p})");
    }
}

/// Runs a touch from `start` through the finger `deltas`.
fn shaped(enabled: bool, start: f64, deltas: &[f64]) -> Vec<f64> {
    let mut shaper = Shaper::new(VolumeLaw::TouchOsc.scale(), enabled);
    shaper.start(start);
    deltas.iter().map(|d| shaper.move_by(*d)).collect()
}

#[track_caller]
fn assert_trace(start: f64, deltas: &[f64], expected: &[f64]) {
    let got = shaped(true, start, deltas);
    assert_eq!(got.len(), expected.len());
    for (i, (g, e)) in got.iter().zip(expected).enumerate() {
        assert!(close(*g, *e), "move {i}: {g} != {e} (all: {got:?})");
    }
}

// The reference traces: `fader_script.lua` 2.5.4's own
// `applyFirstMovementScaling`, run under Lua 5.4 with TouchOSC's relative
// fader (each value = the previous value + the finger's delta, clamped to
// 0..1; the script's result is written back when it differs by > 1e-4).

#[test]
fn a_small_first_move_is_forced_to_one_tenth_db_then_compensated() {
    assert_trace(
        0.7294,
        &[0.002, 0.004, 0.004, 0.004, 0.004, 0.004, 0.004],
        &[
            0.7335579835647315,
            0.7347579835647314,
            0.7367579835647314,
            0.7395579835647315,
            0.7426179835647314,
            0.7457157613425092,
            0.7488513168980647,
        ],
    );
    assert_trace(
        0.7294,
        &[-0.001, -0.005, -0.005, -0.005, -0.005, -0.005],
        &[
            0.7252188672575739,
            0.7237188672575738,
            0.7212188672575739,
            0.717718867257574,
            0.713893867257574,
            0.7100216450353517,
        ],
    );
}

#[test]
fn the_forced_first_step_is_one_tenth_db_and_the_reaction_scales_are_03_05_07() {
    let start = 0.7294;
    let got = shaped(true, start, &[0.002, 0.004, 0.004, 0.004]);
    let step_db = value2db(to_live(got[0])) - value2db(to_live(start));
    // The bisection finds the step within 1e-4 of Live's value (< 0.005 dB).
    assert!((step_db - 0.1).abs() < 0.005, "{step_db}");
    for (i, scale) in [0.3, 0.5, 0.7].iter().enumerate() {
        let moved = got[i + 1] - got[i];
        assert!(
            (moved - 0.004 * scale).abs() < 1e-12,
            "move {}: {moved}",
            i + 1
        );
    }
}

#[test]
fn a_first_move_that_its_scaling_leaves_short_of_one_tenth_db_is_forced() {
    // The raw first move is 0.105 dB, the 0.9-scaled one 0.095 dB: forced to
    // 0.1 dB, with no reaction moves after it (the speed then grows 0.9→1.0).
    assert_trace(
        0.7294,
        &[0.0044, 0.004, 0.004, 0.004],
        &[
            0.7335579835647315,
            0.7366557613425092,
            0.7397913168980648,
            0.7429646502313981,
        ],
    );
    assert_trace(
        0.7294,
        &[-0.0044, -0.004, -0.004, -0.004],
        &[
            0.7252188672575739,
            0.7221210894797961,
            0.7189855339242406,
            0.7158122005909072,
        ],
    );
    // The same at −6 dB, far from 0 dB: the change is the difference to the
    // start's level (+0.106 dB raw, +0.096 dB scaled).
    assert_trace(
        0.5,
        &[0.0037, 0.004, 0.004, 0.004],
        &[
            0.5034855318101449,
            0.5065833095879226,
            0.5097188651434782,
            0.5128921984768116,
        ],
    );
    assert_trace(
        0.5,
        &[-0.0037, -0.004, -0.004, -0.004],
        &[
            0.49654184077695207,
            0.4928973963325076,
            0.4892085074436187,
            0.4854751741102854,
        ],
    );
}

#[test]
fn a_large_move_passes_unscaled() {
    assert_trace(
        0.5,
        &[0.05, 0.01, 0.01, 0.005],
        &[
            0.55,
            0.5576500000000001,
            0.5653944444444445,
            0.569313888888889,
        ],
    );
    assert_trace(
        0.3,
        &[0.001, 0.003, 0.003, 0.003, 0.04, 0.02, 0.01, 0.003, 0.003],
        &[
            0.30273073174101717,
            0.3036307317410172,
            0.3051307317410172,
            0.30723073174101717,
            0.34723073174101715,
            0.36723073174101717,
            0.3762307317410172,
            0.3789640650743505,
            0.3817307317410172,
        ],
    );
}

#[test]
fn the_speed_grows_from_09_to_10_over_the_first_moves_then_is_raw() {
    assert_trace(
        0.5,
        &[
            0.02, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01, 0.01,
        ],
        &[
            0.518,
            0.5257444444444445,
            0.5335833333333334,
            0.5415166666666668,
            0.5495444444444445,
            0.5576666666666668,
            0.5658833333333334,
            0.5741944444444446,
            0.5826000000000001,
            0.5911000000000002,
            0.5996944444444446,
            0.6096944444444446,
            0.6196944444444447,
        ],
    );
    // Below the linear range (Live value < 0.7) there is no 0.85 factor.
    assert_trace(
        0.1,
        &[0.003; 16],
        &[
            0.10270000000000001,
            0.10543333333333335,
            0.10820000000000002,
            0.11100000000000002,
            0.11383333333333336,
            0.11670000000000003,
            0.11960000000000003,
            0.12260000000000003,
            0.12560000000000002,
            0.12860000000000002,
            0.13160000000000002,
            0.13460000000000003,
            0.13760000000000003,
            0.14060000000000003,
            0.14360000000000003,
            0.14660000000000004,
        ],
    );
}

#[test]
fn the_value_is_clamped_before_the_move_is_measured() {
    assert_trace(
        0.99,
        &[0.001, 0.02, 0.02, 0.02],
        &[
            0.9948510488324502,
            0.9963957341827152,
            0.9981978670913576,
            0.9994593601274073,
        ],
    );
}

#[test]
fn a_reshape_under_1e_4_leaves_touchoscs_value_raw() {
    assert_trace(
        0.2,
        &[0.02, 0.0002, 0.0002, 0.0002, 0.0002],
        &[
            0.218,
            0.2182,
            0.2184,
            0.21860000000000002,
            0.21880000000000002,
        ],
    );
}

#[test]
fn no_move_changes_nothing_and_shaping_off_is_raw() {
    assert_eq!(shaped(true, 0.4, &[0.0, 0.0]), vec![0.4, 0.4]);
    assert_eq!(
        shaped(false, 0.5, &[0.002, 0.004, 0.6, -2.0]),
        vec![0.502, 0.506, 1.0, 0.0]
    );
    // A new touch starts over: the first move is forced again.
    let mut shaper = Shaper::new(VolumeLaw::TouchOsc.scale(), true);
    shaper.start(0.7294);
    shaper.move_by(0.05);
    shaper.start(0.7294);
    assert_close(shaper.move_by(0.002), 0.7335579835647315);
    // A start outside 0..1 is clamped.
    shaper.start(1.4);
    assert_eq!(shaper.move_by(0.0), 1.0);
}

#[test]
fn lives_law_is_lives_value_and_touchoscs_is_the_power() {
    // #63: Live's own law is no conversion at all.
    let live = VolumeLaw::Live;
    assert_eq!(VolumeLaw::default(), VolumeLaw::Live);
    assert_eq!(live.to_live(0.85), 0.85);
    assert_eq!(live.to_pos(0.7), 0.7);
    for (p, v) in [(-0.5, 0.0), (1.5, 1.0)] {
        assert_eq!(live.to_live(p), v, "to_live({p})");
        assert_eq!(live.to_pos(p), v, "to_pos({p})");
    }
    let tosc = VolumeLaw::TouchOsc;
    assert_close(tosc.to_live(0.5), to_live(0.5));
    assert_close(tosc.to_pos(0.85), to_pos(0.85));
    // A position on TouchOSC's scale (the meter's calibration) moves to
    // the position of the same Live volume.
    assert_close(live.from_touchosc(0.5), 0.6997929327975979);
    assert_close(live.from_touchosc(to_pos(0.85)), 0.85);
    assert_close(tosc.from_touchosc(0.3), 0.3);
    assert_eq!(VolumeLaw::from(FaderLaw::Live), VolumeLaw::Live);
    assert_eq!(VolumeLaw::from(FaderLaw::Touchosc), VolumeLaw::TouchOsc);
}

#[test]
fn a_touch_on_lives_law_goes_the_way_it_went_before_the_shared_fader() {
    // Written down from this app's own fader before `wstack_look` took its
    // place (#324): a strip of 248 px, the finger's steps in px.
    let ways: [(f64, [f64; 14], [f64; 14]); 4] = [
        (
            0.85,
            [
                1.0, 1.0, 2.0, 1.0, 3.0, 2.0, 4.0, 3.0, 5.0, 4.0, 3.0, 2.0, 1.0, 1.0,
            ],
            [
                0.853629, 0.856752, 0.863073, 0.866272, 0.875983, 0.882534, 0.895786, 0.905840,
                0.922787, 0.936496, 0.946893, 0.954957, 0.958990, 0.963022,
            ],
        ),
        (
            0.6,
            [
                -2.0, -3.0, -3.0, -4.0, -5.0, -4.0, -6.0, -5.0, -12.0, -5.0, -4.0, -3.0, -2.0, -1.0,
            ],
            [
                0.592742, 0.581720, 0.570565, 0.555511, 0.536470, 0.521057, 0.497670, 0.477957,
                0.429570, 0.409633, 0.393504, 0.381272, 0.373208, 0.369176,
            ],
        ),
        (
            0.12,
            [
                1.0, -1.0, 2.0, -3.0, 2.0, 4.0, 6.0, 9.0, 14.0, 9.0, 4.0, -4.0, -9.0, -2.0,
            ],
            [
                0.123629, 0.119955, 0.127392, 0.116102, 0.123719, 0.139131, 0.162518, 0.198002,
                0.254453, 0.290744, 0.306694, 0.290565, 0.253871, 0.245806,
            ],
        ),
        (
            0.004,
            [
                0.5, 0.5, 0.5, 1.0, 1.0, -1.0, -2.0, -2.0, 1.0, 1.0, 2.0, 4.0, 4.0, 2.0,
            ],
            [
                0.005815, 0.007651, 0.009511, 0.013274, 0.017082, 0.013229, 0.005434, 0.000121,
                0.004153, 0.008185, 0.016250, 0.032379, 0.048508, 0.056572,
            ],
        ),
    ];
    for (start, px, want) in ways {
        let mut shaper = Shaper::new(VolumeLaw::Live.scale(), true);
        shaper.set_travel(248.0);
        shaper.start(start);
        for (step, want) in px.iter().zip(want) {
            let got = shaper.move_by(step / 248.0);
            assert!((got - want).abs() < 1e-4, "from {start}: {got}, not {want}");
        }
    }
}

#[test]
fn the_forced_first_step_is_one_tenth_db_on_the_faders_own_law() {
    // −10 dB on Live's law is position 0.6; +0.1 dB is Live's 0.6025 (the
    // bisection's 14 halvings), on TouchOSC's law another position.
    let step = |law: VolumeLaw| {
        let mut shaper = Shaper::new(law.scale(), true);
        shaper.start(0.6);
        shaper.move_by(0.001)
    };
    assert_eq!(step(VolumeLaw::Live), 0.602508544921875);
    assert_ne!(step(VolumeLaw::TouchOsc), step(VolumeLaw::Live));
}

#[test]
fn a_laws_scale_ends_at_silence_and_at_the_top() {
    for law in [VolumeLaw::Live, VolumeLaw::TouchOsc] {
        let scale = law.scale();
        assert_eq!(scale.ends(), (f64::NEG_INFINITY, 6.0), "{law:?}");
        assert_eq!([0.0, 1.0].map(|p| scale.value(p)), [f64::NEG_INFINITY, 6.0]);
        assert_eq!(
            [f64::NEG_INFINITY, -70.0, 6.0].map(|db| scale.part(db)),
            [0.0, 0.0, 1.0]
        );
        let half = scale.part(-6.0);
        assert!((scale.value(half) + 6.0).abs() < 0.005, "{law:?}: {half}");
    }
}
