use super::*;
use wstack_look::finger::Down;

const NOW: i64 = 10_000_000_000;

fn day(first_ms: i64, last_ms: i64) -> HistoryDay {
    HistoryDay { first_ms, last_ms }
}

/// A sample at `t` with the reading `v` and no fader.
fn at(t: i64, v: Option<i16>) -> Sample {
    Sample {
        t,
        v,
        f: None,
        p: None,
        s: None,
    }
}

/// A column with the reading `v` and the fader `f`.
fn col(v: Option<i16>, f: Option<i16>) -> Column {
    Column {
        v,
        f,
        p: None,
        s: None,
    }
}

#[test]
fn a_mic_has_input_and_all_mics_an_output_lufs_and_a_single_tab_shows_no_row() {
    let of = |target| Point::of(Some(LufsSpec { target }));
    assert_eq!(Point::of(None), Point::None);
    assert_eq!((of(None), of(Some(-25))), (Point::Out, Point::In));
    let labels = |p: Point| tabs(p).iter().map(|t| t.label(p)).collect::<Vec<_>>();
    assert_eq!(labels(Point::None), ["EQ"]);
    assert_eq!(labels(Point::Out), ["EQ", "LUFS"]);
    assert_eq!(labels(Point::In), ["EQ", "INPUT", "ALL MICS"]);
    let rows = [Point::None, Point::Out, Point::In].map(tab_row);
    assert_eq!(rows, [false, true, true]);
    let shown = |kept| [Point::None, Point::Out, Point::In].map(|p| shown_tab(kept, p));
    assert_eq!(shown(Tab::Eq), [Tab::Eq, Tab::Eq, Tab::Eq]);
    assert_eq!(shown(Tab::Lufs), [Tab::Eq, Tab::Lufs, Tab::Lufs]);
    assert_eq!(shown(Tab::Mics), [Tab::Eq, Tab::Eq, Tab::Mics]);
    let names = [Tab::Eq, Tab::Lufs, Tab::Mics].map(Tab::name);
    assert_eq!(names, ["eq", "lufs", "mics"]);
}

#[test]
fn the_windows_are_ten_minutes_one_hour_and_three_or_the_service() {
    let ten = ("10 MIN", Window::Span(600_000));
    let hour = ("1 H", Window::Span(3_600_000));
    let three = ("3 H", Window::Span(10_800_000));
    assert_eq!(windows(Point::Out), [ten, hour, three]);
    assert_eq!(
        windows(Point::In),
        [ten, hour, ("SERVICE", Window::Service)]
    );
    assert_eq!(DEFAULT_SPAN_MS, 600_000);
    assert_eq!(MAX_SPAN_MS, 10_800_000);
    assert_eq!(MIN_DAY_SPAN_MS, 60_000);
    assert_eq!(LIVE_EDGE_MS, 1000);
    assert_eq!(
        (SECOND_MS, MINUTE_MS, HOUR_MS, DAY_MS),
        (1000, 60_000, 3_600_000, 86_400_000)
    );
}

#[test]
fn a_live_window_ends_now_and_shows_no_now_chip() {
    let v = View::live(600_000);
    assert!(v.is_live());
    assert_eq!(v.window(1_000_000), (400_000, 1_000_000));
    assert!(v.chip_on(600_000));
    assert!(!v.chip_on(3_600_000));
    let back = View {
        span: 600_000,
        end: Some(500_000),
        day: None,
        since: None,
    };
    assert!(!back.is_live());
    assert_eq!(back.window(1_000_000), (-100_000, 500_000));
    let past = View::live(600_000).pick_day(day(1, 2), false);
    assert!(!past.is_live());
    assert!(!past.chip_on(600_000));
}

#[test]
fn a_window_chip_keeps_the_end_and_from_a_day_starts_at_its_first_reading() {
    let live = View::live(600_000).pick_span(3_600_000, NOW);
    assert_eq!(live, View::live(3_600_000));
    let back = View {
        span: 600_000,
        end: Some(500_000),
        day: None,
        since: None,
    }
    .pick_span(10_800_000, NOW);
    assert_eq!(back.end, Some(500_000));
    assert_eq!(back.span, 10_800_000);
    let past = View::live(600_000).pick_day(day(100_000, 5_000_000), false);
    let picked = past.pick_span(3_600_000, NOW);
    assert_eq!(
        picked,
        View {
            span: 3_600_000,
            end: Some(3_700_000),
            day: None,
            since: None,
        }
    );
    // A day whose start plus the window reaches now is the live edge.
    assert_eq!(past.pick_span(3_600_000, 3_701_000).end, None);
    assert_eq!(past.pick_span(3_600_000, 3_701_001).end, Some(3_700_000));
}

#[test]
fn now_and_today_go_back_to_the_live_edge_keeping_the_window() {
    let back = View {
        span: 3_600_000,
        end: Some(500_000),
        day: None,
        since: None,
    };
    assert_eq!(back.to_now(), View::live(3_600_000));
    let d = day(100_000, 5_000_000);
    assert_eq!(back.pick_day(d, true), View::live(3_600_000));
    let past = back.pick_day(d, false);
    assert_eq!(
        past,
        View {
            span: 3_600_000,
            end: None,
            day: Some(d),
            since: None,
        }
    );
    assert!(past.day_on(d));
    assert!(!past.day_on(day(1, 2)));
    assert!(!back.day_on(d));
}

#[test]
fn a_past_day_shows_its_whole_span_at_least_a_minute() {
    let v = |first, last| View::live(600_000).pick_day(day(first, last), false);
    assert_eq!(v(100_000, 5_000_000).window(NOW), (100_000, 5_000_000));
    assert_eq!(v(100_000, 100_000).window(NOW), (100_000, 160_000));
    assert_eq!(v(100_000, 159_999).window(NOW), (100_000, 160_000));
    assert_eq!(v(100_000, 160_001).window(NOW), (100_000, 160_001));
}

#[test]
fn the_live_edge_is_within_a_second_of_now() {
    assert_eq!(settle(9_000, 10_000), None);
    assert_eq!(settle(8_999, 10_000), Some(8_999));
    assert_eq!(settle(10_000, 10_000), None);
}

#[test]
fn a_drag_right_goes_back_in_time_and_never_past_now() {
    let live = View::live(600_000);
    // 600 000 ms over 300 px: 2000 ms a px.
    let back = View::panned(live, 10.0, 300.0, 1_000_000);
    assert_eq!(
        back,
        View {
            span: 600_000,
            end: Some(980_000),
            day: None,
            since: None,
        }
    );
    assert_eq!(View::panned(live, -10.0, 300.0, 1_000_000), live);
    assert_eq!(
        View::panned(back, -5.0, 300.0, 1_000_000).end,
        Some(990_000)
    );
    // Half a px is 1000 ms: still the live edge; a hair more is not.
    assert_eq!(View::panned(live, 0.5, 300.0, 1_000_000).end, None);
    assert_eq!(
        View::panned(live, 0.5005, 300.0, 1_000_000).end,
        Some(998_999)
    );
    // A width of 0 px counts as 1 px.
    assert_eq!(View::panned(live, 1.0, 0.0, 1_000_000).end, Some(400_000));
}

#[test]
fn a_dragged_day_becomes_a_window_of_its_span_at_most_three_hours() {
    let long = View::live(600_000).pick_day(day(1_000_000, 15_400_000), false);
    let v = View::panned(long, 1.0, 300.0, NOW);
    assert_eq!(v.span, 10_800_000);
    assert_eq!(v.day, None);
    // 14 400 000 ms over 300 px: 48 000 ms a px.
    assert_eq!(v.end, Some(15_352_000));
    let short = View::live(600_000).pick_day(day(1_000_000, 8_200_000), false);
    assert_eq!(View::panned(short, 0.0, 300.0, NOW).span, 7_200_000);
}

#[test]
fn the_service_window_runs_from_its_start_to_now() {
    let running = Some(Service::Since(NOW - 5_000_000));
    let v = View::opening(3_600_000, true, running);
    assert_eq!(v.window(NOW), (NOW - 5_000_000, NOW));
    assert_eq!(v.window(NOW + 1000), (NOW - 5_000_000, NOW + 1000));
    assert!(v.is_live() && v.service_on(running) && !v.chip_on(3_600_000));
    assert_eq!(v.state(), "live");
    // At least a minute, at most the day the hub answers.
    let began = |ago: i64| View::live(600_000).pick_service(Service::Since(NOW - ago));
    assert_eq!(began(1000).window(NOW), (NOW - 60_000, NOW));
    assert_eq!(began(2 * DAY_MS).window(NOW), (NOW - DAY_MS, NOW));
    // Another window, NOW › and a drag leave it, a drag with its span.
    assert_eq!(v.pick_span(600_000, NOW), View::live(600_000));
    assert_eq!(v.to_now(), View::live(3_600_000));
    let dragged = View::panned(v, 30.0, 300.0, NOW);
    assert_eq!((dragged.span, dragged.since), (5_000_000, None));
    assert_eq!(dragged.end, Some(NOW - 500_000));
    let long = View::panned(began(4 * HOUR_MS), 30.0, 300.0, NOW);
    assert_eq!(long.span, MAX_SPAN_MS);
}

#[test]
fn a_kept_service_shows_whole_and_a_card_never_opens_on_it() {
    let d = day(100_000, 5_000_000);
    let past = Some(Service::Past(d));
    let v = View::live(600_000).pick_service(Service::Past(d));
    assert_eq!(v, View::live(600_000).pick_day(d, false));
    assert!(v.service_on(past));
    assert!(!v.service_on(Some(Service::Past(day(1, 2)))));
    assert!(!v.service_on(None) && !View::live(600_000).service_on(None));
    assert!(!View::live(600_000).service_on(past));
    assert_eq!(View::opening(600_000, true, past), View::live(600_000));
    assert_eq!(View::opening(600_000, true, None), View::live(600_000));
    let running = Some(Service::Since(NOW));
    assert_eq!(View::opening(600_000, false, running), View::live(600_000));
}

#[test]
fn an_input_points_day_chip_is_the_running_service_for_today_only() {
    let v = View::live(600_000);
    let d = day(100_000, 5_000_000);
    let running = Some(Service::Since(NOW - 5_000_000));
    assert_eq!(
        v.pick_chip(d, true, running),
        v.pick_service(Service::Since(NOW - 5_000_000))
    );
    assert_eq!(v.pick_chip(d, false, running), v.pick_day(d, false));
    // No running service: the day chip as an output point's.
    assert_eq!(v.pick_chip(d, true, Some(Service::Past(d))), v.to_now());
    assert_eq!(v.pick_chip(d, true, None), v.to_now());
}

#[test]
fn a_view_names_its_state() {
    assert_eq!(View::live(600_000).state(), "live");
    let back = View {
        span: 600_000,
        end: Some(1),
        day: None,
        since: None,
    };
    assert_eq!(back.state(), "back");
    assert_eq!(back.pick_day(day(1, 2), false).state(), "day");
}

#[test]
fn a_press_is_a_drag_after_six_px_and_a_hold_after_350_ms() {
    let finger = Down::touch(21, true);
    let mut p = Press::down(100.0, 0.0, finger);
    assert!(p.is(21));
    assert!(!p.is(22));
    assert_eq!(p.x0(), 100.0);
    assert_eq!(p.moved(105.999), Gesture::Still);
    assert_eq!(p.moved(94.001), Gesture::Still);
    assert!(!p.dragged());
    assert_eq!(p.moved(106.0), Gesture::Pan(6.0));
    assert!(p.dragged());
    // Once dragging, every move pans.
    assert_eq!(p.moved(101.0), Gesture::Pan(1.0));
    assert!(!p.check(1000.0));
    assert!(!p.holding());

    let mut left = Press::down(100.0, 0.0, finger);
    assert_eq!(left.moved(94.0), Gesture::Pan(-6.0));

    let mut h = Press::down(100.0, 1000.0, finger);
    assert!(!h.check(1349.999));
    assert!(h.check(1350.0));
    assert!(h.holding());
    assert!(!h.check(2000.0));
    assert_eq!(h.moved(150.0), Gesture::Cursor(150.0));
    assert!(!h.dragged());
    assert_eq!(HOLD_MS, 350.0);
    assert_eq!(DRAG_PX, 6.0);
}

#[test]
fn a_finger_whose_end_never_came_is_ended_by_the_next_primary_one() {
    let held = Press::down(100.0, 0.0, Down::touch(21, true));
    assert_eq!(on_down(None, Down::touch(21, true)), OnDown::Start);
    // A second finger beside the held one: nothing.
    assert_eq!(on_down(Some(&held), Down::touch(22, false)), OnDown::Ignore);
    // A primary finger: the held one's end never came.
    assert_eq!(on_down(Some(&held), Down::touch(22, true)), OnDown::Restart);
    // The held pointer's own next down.
    assert_eq!(
        on_down(Some(&held), Down::touch(21, false)),
        OnDown::Restart
    );
    // A mouse never ends a finger's press.
    let mouse = Down {
        id: 1,
        kind: Some(Pointer::Mouse),
        primary: true,
    };
    assert_eq!(on_down(Some(&held), mouse), OnDown::Ignore);
}

#[test]
fn places_read_as_css_percents_and_fingers_as_fractions() {
    assert_eq!(pct(0.0), "0.000%");
    assert_eq!(pct(500.0), "50.000%");
    assert_eq!(pct(458.3333), "45.833%");
    assert_eq!(x_frac(150.0, 100.0, 200.0), 0.25);
    assert_eq!(x_frac(50.0, 100.0, 200.0), -0.25);
    assert_eq!(x_frac(101.0, 100.0, 0.0), 1.0);
}

#[test]
fn the_live_edge_records_a_reading_a_second() {
    assert_eq!(second_of(12_345), 12_000);
    assert_eq!(second_of(12_000), 12_000);
    assert_eq!(second_of(-1), -1000);
    assert_eq!(edge_reading(Some(-230), false), Some(-230));
    assert_eq!(edge_reading(Some(-230), true), None);
    assert_eq!(edge_reading(None, false), None);
    let mut tail = vec![at(1000, Some(-1))];
    push_reading(&mut tail, 2000, (Some(-2), Some(-45)), (None, None), 0);
    push_reading(
        &mut tail,
        2000,
        (Some(-9), Some(-9)),
        (Some(true), Some(31)),
        0,
    );
    push_reading(&mut tail, 1000, (Some(-9), None), (None, None), 0);
    let two = Sample {
        t: 2000,
        v: Some(-2),
        f: Some(-45),
        p: None,
        s: None,
    };
    assert_eq!(tail, vec![at(1000, Some(-1)), two]);
    push_reading(&mut tail, 3000, (None, None), (None, None), 2000);
    assert_eq!(tail, vec![two, at(3000, None)]);
    let mut empty = Vec::new();
    push_reading(&mut empty, 5000, (Some(-5), None), (None, None), 0);
    assert_eq!(empty, vec![at(5000, Some(-5))]);
}

#[test]
fn the_hub_is_asked_again_each_minute_and_for_days_every_5_s_until_known() {
    let r = |t, live, known| refresh(t, live, known);
    assert_eq!(
        r(60, true, true),
        Refresh {
            series: true,
            days: true
        }
    );
    assert_eq!(
        r(60, false, true),
        Refresh {
            series: false,
            days: true
        }
    );
    assert_eq!(
        r(59, true, true),
        Refresh {
            series: false,
            days: false
        }
    );
    assert_eq!(
        r(61, true, true),
        Refresh {
            series: false,
            days: false
        }
    );
    assert_eq!(
        r(120, true, true),
        Refresh {
            series: true,
            days: true
        }
    );
    assert_eq!(
        r(5, true, false),
        Refresh {
            series: false,
            days: true
        }
    );
    assert_eq!(
        r(5, true, true),
        Refresh {
            series: false,
            days: false
        }
    );
    assert_eq!(
        r(4, true, false),
        Refresh {
            series: false,
            days: false
        }
    );
    assert_eq!(
        r(6, false, false),
        Refresh {
            series: false,
            days: false
        }
    );
}

#[test]
fn the_time_step_is_calm_with_at_most_seven_ticks() {
    assert_eq!(time_step(600_000), 120_000);
    assert_eq!(time_step(839_999), 120_000);
    assert_eq!(time_step(840_000), 300_000);
    assert_eq!(time_step(419_999), 60_000);
    assert_eq!(time_step(420_000), 120_000);
    assert_eq!(time_step(3_600_000), 600_000);
    assert_eq!(time_step(10_800_000), 1_800_000);
    assert_eq!(time_step(i64::MAX / 8), 720 * 60_000);
    assert_eq!(MAX_TICKS, 7);
    assert_eq!(TICK_MINUTES, [1, 2, 5, 10, 15, 30, 60, 120, 180, 360, 720]);
    for span in (60_000..=86_400_000).step_by(37_000) {
        for t0 in [0, 1, 59_999, 1_234_567] {
            for offset in [0, 3_600_000, 7_200_000, -18_000_000] {
                let n = time_ticks(t0, t0 + span, offset).len();
                assert!(n <= 7, "{span} from {t0}: {n} ticks");
                assert!(n >= 1, "{span} from {t0}: no tick");
            }
        }
    }
}

#[test]
fn time_ticks_fall_on_whole_local_steps() {
    assert_eq!(
        time_ticks(0, 600_000, 0),
        vec![0, 120_000, 240_000, 360_000, 480_000, 600_000]
    );
    assert_eq!(
        time_ticks(1, 600_000, 0),
        vec![120_000, 240_000, 360_000, 480_000, 600_000]
    );
    assert_eq!(time_ticks(0, 600_000, 3_600_000)[0], 0);
    // One minute east of UTC: local whole two minutes.
    assert_eq!(time_ticks(0, 600_000, 60_000)[0], 60_000);
    assert_eq!(time_ticks(-1, 600_000, 0)[0], 0);
    assert_eq!(time_ticks(-120_001, 0, 0)[0], -120_000);
}

#[test]
fn a_time_lies_across_the_box() {
    assert_eq!(x_of(0, 0, 1000), 0.0);
    assert_eq!(x_of(250, 0, 1000), 250.0);
    assert_eq!(x_of(2000, 1000, 5000), 250.0);
    assert_eq!(x_of(1000, 1000, 1000), 0.0);
}

#[test]
fn times_read_as_the_local_clock() {
    assert_eq!(hh_mm(0, 3_600_000), "01:00");
    assert_eq!(hh_mm(3_723_000, 0), "01:02");
    assert_eq!(hh_mm(-1000, 0), "23:59");
    assert_eq!(hh_mm(86_399_000, 0), "23:59");
    assert_eq!(hh_mm_ss(3_723_000, 0), "01:02:03");
    assert_eq!(hh_mm_ss(3_723_999, 3_600_000), "02:02:03");
    assert_eq!(hh_mm_ss(-1, 0), "23:59:59");
}

#[test]
fn a_local_day_turns_at_local_midnight() {
    assert_eq!(local_day(0, 0), 0);
    assert_eq!(local_day(-1, 0), -1);
    assert_eq!(local_day(86_399_999, 0), 0);
    assert_eq!(local_day(86_400_000, 0), 1);
    assert_eq!(local_day(82_800_000, 3_600_000), 1);
    assert_eq!(local_day(82_799_999, 3_600_000), 0);
}

#[test]
fn the_calendar_dates_are_right() {
    assert_eq!(civil(0), (1970, 1, 1));
    assert_eq!(civil(-1), (1969, 12, 31));
    assert_eq!(civil(20_772), (2026, 11, 15));
    assert_eq!(civil(19_782), (2024, 2, 29));
    assert_eq!(civil(11_017), (2000, 3, 1));
    assert_eq!(civil(11_016), (2000, 2, 29));
    assert_eq!(civil(58), (1970, 2, 28));
    assert_eq!(civil(59), (1970, 3, 1));
    assert_eq!(civil(364), (1970, 12, 31));
    assert_eq!(civil(365), (1971, 1, 1));
}

#[test]
fn a_date_is_the_day_that_has_it() {
    // Four hundred years of days, and the day before 1970.
    for day in -1..146_097 {
        let (year, month, date) = civil(day);
        assert_eq!(day_of(year, month, date), day, "{date}.{month}.{year}");
    }
}

#[test]
fn a_day_chip_says_today_or_its_weekday_and_date() {
    assert_eq!(day_label(20_773, 20_773), "TODAY");
    assert_eq!(day_label(20_772, 20_773), "SUN 15.11");
    assert_eq!(day_label(19_782, 20_773), "THU 29.2");
    assert_eq!(day_label(11_017, 20_773), "WED 1.3");
    assert_eq!(day_label(-1, 0), "WED 31.12");
    assert_eq!(day_label(20_774, 20_773), "TUE 17.11");
}

#[test]
fn the_cursor_reads_the_column_under_the_finger() {
    assert_eq!(cursor_time(0.5, 0, 1000), 500);
    assert_eq!(cursor_time(-1.0, 0, 1000), 0);
    assert_eq!(cursor_time(2.0, 0, 1000), 1000);
    assert_eq!(cursor_time(0.0004, 0, 1000), 0);
    assert_eq!(cursor_time(0.0005, 0, 1000), 1);
    assert_eq!(column_at(0, 0, 600_000), 0);
    assert_eq!(column_at(-5, 0, 600_000), 0);
    assert_eq!(column_at(4999, 0, 600_000), 0);
    assert_eq!(column_at(5000, 0, 600_000), 1);
    assert_eq!(column_at(600_000, 0, 600_000), 119);
    assert_eq!(column_at(900_000, 0, 600_000), 119);
    assert_eq!(column_at(5, 5, 5), 0);
}

#[test]
fn the_cursor_text_is_its_time_value_and_fader() {
    assert_eq!(
        cursor_text(3_723_000, col(Some(-228), None), 0),
        "01:02:03 \u{b7} \u{2212}22.8"
    );
    assert_eq!(
        cursor_text(3_723_000, col(Some(-228), Some(-35)), 0),
        "01:02:03 \u{b7} \u{2212}22.8 \u{b7} FADER \u{2212}3.5 dB"
    );
    assert_eq!(
        cursor_text(3_723_000, col(None, Some(20)), 0),
        "01:02:03 \u{b7} no reading \u{b7} FADER +2.0 dB"
    );
    assert_eq!(
        cursor_text(0, col(Some(-700), None), 0),
        "00:00:00 \u{b7} \u{2212}\u{221e}"
    );
}

#[test]
fn the_api_urls_encode_the_point() {
    assert_eq!(
        history_url("band", "live_set tracks 1", 1000, 2000),
        "/api/lufs/history?instance=band&target=live_set%20tracks%201&from=1000&to=2000"
    );
    assert_eq!(
        days_url("band", "live_set tracks 1"),
        "/api/lufs/days?instance=band&target=live_set%20tracks%201"
    );
}

#[test]
fn the_api_answers_read_as_the_series_or_why_not() {
    let ok = series_answer(200, r#"{"from":1000,"step_ms":1000,"values":[-230,null]}"#);
    assert_eq!(
        ok,
        Ok(HistorySeries {
            from: 1000,
            step_ms: 1000,
            values: vec![Some(-230), None],
            fader: Vec::new(),
            play: Vec::new(),
            song: Vec::new(),
            songs: Default::default(),
        })
    );
    assert!(
        series_answer(200, "{")
            .unwrap_err()
            .starts_with("unreadable history")
    );
    assert_eq!(
        series_answer(400, r#"{"code":"BAD_WINDOW","message":"too long"}"#),
        Err("HTTP 400: too long".to_string())
    );
    assert_eq!(
        days_answer(200, r#"{"days":[{"first_ms":1,"last_ms":2}]}"#),
        Ok(vec![day(1, 2)])
    );
    assert!(
        days_answer(200, "[")
            .unwrap_err()
            .starts_with("unreadable days")
    );
    assert_eq!(
        days_answer(403, " nope "),
        Err("HTTP 403: nope".to_string())
    );
}

#[test]
fn a_window_that_starts_later_places_its_samples_the_same() {
    let base = 1_000_000;
    let samples = vec![
        at(base - 1, Some(-100)),
        at(base, Some(-200)),
        at(base + 4999, Some(-200)),
        at(base + 5000, Some(-300)),
        at(base + 599_999, Some(-400)),
        at(base + 600_000, Some(-500)),
    ];
    let cols = columns(&samples, base, base + 600_000);
    assert_eq!(cols.len(), 120);
    assert_eq!(cols[0].v, Some(-200));
    assert_eq!(cols[1].v, Some(-300));
    assert_eq!(cols[119].v, Some(-400));
    assert_eq!(cols.iter().filter(|c| c.v.is_some()).count(), 3);
    // A short window from later on: one column a second.
    let short = columns(&[at(base + 59_000, Some(-1))], base, base + 60_000);
    assert_eq!(short.len(), 60);
    assert_eq!(short[59].v, Some(-1));
    assert_eq!(column_at(base + 5000, base, base + 600_000), 1);
    assert_eq!(column_at(base + 59_500, base, base + 60_000), 59);
    assert_eq!(column_at(base + 30_000, base, base + 60_000), 30);
    assert_eq!(cursor_time(0.5, base, base + 1000), base + 500);
    assert_eq!(cursor_time(1.0, base, base + 1000), base + 1000);
    assert_eq!(x_of(base + 250, base, base + 1000), 250.0);
}

#[test]
fn a_day_chip_is_today_only_for_todays_first_reading() {
    assert_eq!(day_chip(20_773, 20_773), ("TODAY".to_string(), true));
    assert_eq!(day_chip(20_772, 20_773), ("SUN 15.11".to_string(), false));
}

/// 2026-11-14 00:00 UTC (a Saturday) and a day in ms.
const SAT_UTC: i64 = 20_771 * 86_400_000;
const D: i64 = 86_400_000;
const H: i64 = 3_600_000;

#[test]
fn a_day_chip_names_the_utc_day_its_file_holds_and_today_is_judged_alike() {
    // PR #223's review: at UTC+1 the 14.11 file's first reading at 23:30
    // UTC is 15.11 locally; labelled by the local day both files read
    // `SUN 15.11` and both were TODAY.
    let late = day(
        SAT_UTC + 23 * H + 30 * 60_000,
        SAT_UTC + 23 * H + 59 * 60_000,
    );
    let sunday = day(SAT_UTC + D + 9 * H, SAT_UTC + D + 12 * H);
    let noon = SAT_UTC + D + 12 * H;
    assert_eq!(day_chip_at(late, noon), ("SAT 14.11".to_string(), false));
    assert_eq!(day_chip_at(sunday, noon), ("TODAY".to_string(), true));
    // 00:30 on Monday at UTC+1 is still Sunday in UTC: its file is today.
    let monday_local = SAT_UTC + D + 23 * H + 30 * 60_000;
    assert_eq!(
        day_chip_at(sunday, monday_local),
        ("TODAY".to_string(), true)
    );
    assert_eq!(
        day_chip_at(late, monday_local),
        ("SAT 14.11".to_string(), false)
    );
    // A day later Sunday's file is a past day.
    assert_eq!(
        day_chip_at(sunday, SAT_UTC + 2 * D),
        ("SUN 15.11".to_string(), false)
    );
    assert_eq!(utc_day(SAT_UTC), 20_771);
    assert_eq!(utc_day(SAT_UTC - 1), 20_770);
    assert_eq!(utc_day(SAT_UTC + D - 1), 20_771);
}

#[test]
fn each_time_tick_is_labelled_with_its_own_offset_across_a_dst_switch() {
    // 2026-10-25: CEST (UTC+2) ends at 01:00 UTC, CET (UTC+1) after it.
    let midnight = 20_751 * D;
    let switch = midnight + H;
    let offset_of = |t: i64| if t < switch { 2 * H } else { H };
    let marks = tick_marks(midnight, midnight + 2 * H, offset_of);
    let times: Vec<i64> = marks.iter().map(|(t, _)| t - midnight).collect();
    assert_eq!(times, [0, 30 * 60_000, H, H + 30 * 60_000, 2 * H]);
    let labels: Vec<&str> = marks.iter().map(|(_, l)| l.as_str()).collect();
    assert_eq!(labels, ["02:00", "02:30", "02:00", "02:30", "03:00"]);
    // The cursor over a tick reads the tick's own time.
    assert!(
        cursor_text(
            midnight + 30 * 60_000,
            col(None, None),
            offset_of(midnight + 30 * 60_000)
        )
        .starts_with("02:30:00")
    );
    // One offset: the ticks of `time_ticks`, each `hh_mm`.
    assert_eq!(
        tick_marks(0, 600_000, |_| 0),
        time_ticks(0, 600_000, 0)
            .into_iter()
            .map(|t| (t, hh_mm(t, 0)))
            .collect::<Vec<_>>()
    );
}

fn series_from(from: i64) -> HistorySeries {
    HistorySeries {
        from,
        step_ms: 1000,
        values: vec![Some(-230)],
        fader: Vec::new(),
        play: Vec::new(),
        song: Vec::new(),
        songs: Default::default(),
    }
}

#[test]
fn the_last_answer_is_kept_apart_from_the_last_ask() {
    let mut a = Answers::default();
    assert_eq!(a.drawn(), None);
    assert!(!a.failed());
    let first = a.ask();
    assert!(a.answer(first, Some(series_from(1))));
    assert_eq!(a.drawn(), Some(&series_from(1)));
    // The newest ask fails: the last answer stays, marked as failed.
    let second = a.ask();
    assert!(!a.failed(), "an ask on its way has not failed");
    assert!(!a.answer(second, None));
    assert!(a.failed());
    assert_eq!(a.drawn(), Some(&series_from(1)));
    // A newer ask clears the failure; an older answer is dropped.
    let third = a.ask();
    assert!(!a.failed());
    assert!(!a.answer(second, Some(series_from(2))));
    assert!(!a.answer(first, None));
    assert!(!a.failed());
    assert_eq!(a.drawn(), Some(&series_from(1)));
    assert!(a.answer(third, Some(series_from(3))));
    assert_eq!(a.drawn(), Some(&series_from(3)));
    assert!(!a.failed());
    assert_eq!(third, first + 2);
}

#[test]
fn a_failed_ask_is_asked_again_every_5_s() {
    assert!(retry_series(5, true));
    assert!(retry_series(10, true));
    assert!(!retry_series(6, true));
    assert!(!retry_series(5, false));
}

#[test]
fn the_live_edge_carries_the_set_the_series_ends_on() {
    let mut tail = Vec::new();
    push_reading(
        &mut tail,
        1000,
        (Some(-230), Some(-45)),
        (Some(true), Some(31)),
        0,
    );
    assert_eq!(
        tail,
        vec![Sample {
            t: 1000,
            v: Some(-230),
            f: Some(-45),
            p: Some(true),
            s: Some(31),
        }]
    );
}
