//! Physical reports and the exact uinput frames the host driver returns.

use super::*;
use crate::MouseEvent;
use evdev::EventType;
use openlogi_core::config::{HostSpeed, PrecisionSpeed};

fn axis(code: RelativeAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::RELATIVE.0, code.0, value)
}

fn key(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

fn through(_: HookEvent) -> EventDisposition {
    EventDisposition::PassThrough
}

fn run(
    state: &mut Pointing,
    settings: Option<&Arc<HostPointerSettings>>,
    events: &[InputEvent],
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) -> Vec<InputEvent> {
    let source = EventDevice {
        host_mouse: Some("stable:test-mouse".into()),
        ..EventDevice::default()
    };
    let mut out = Vec::new();
    state.report(settings.cloned(), events, &source, cb, &mut out);
    out
}

#[test]
fn neutral_and_unavailable_settings_preserve_every_native_event() {
    let events = [
        axis(RelativeAxisCode::REL_Y, -1),
        key(KeyCode::BTN_LEFT, 1),
        axis(RelativeAxisCode::REL_WHEEL, -1),
        axis(RelativeAxisCode::REL_WHEEL_HI_RES, -60),
        key(KeyCode::BTN_EXTRA, 1),
        key(KeyCode::BTN_EXTRA, 0),
        key(KeyCode::BTN_LEFT, 0),
    ];
    for settings in [None, Some(Arc::new(HostPointerSettings::default()))] {
        assert_eq!(
            run(
                &mut Pointing::new(true),
                settings.as_ref(),
                &events,
                &through
            ),
            events
        );
    }
}

#[test]
fn precision_drag_uses_both_speeds_and_never_fires_the_thumb_tap() {
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        pointer_speed: HostSpeed::try_from(150).unwrap(),
        precision_speed: PrecisionSpeed::try_from(50).unwrap(),
        precision_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let x = RelativeAxisCode::REL_X;
    let y = RelativeAxisCode::REL_Y;
    let events = [
        key(KeyCode::BTN_SIDE, 1),
        axis(x, 1),
        axis(y, -1),
        axis(x, 1),
        axis(y, -1),
        key(KeyCode::BTN_SIDE, 0),
        axis(x, 2),
        axis(y, -2),
    ];
    assert_eq!(
        run(&mut state, Some(&settings), &events, &|_| panic!(
            "precision drag fired a tap"
        )),
        [axis(x, 1), axis(y, -1), axis(x, 3), axis(y, -3)]
    );
}

#[test]
fn redirected_wheel_keeps_its_axis_across_both_halves_of_a_report() {
    use RelativeAxisCode as A;
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        horizontal_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let events = [
        key(KeyCode::BTN_SIDE, 1),
        axis(A::REL_WHEEL, 1),
        key(KeyCode::BTN_SIDE, 0),
        axis(A::REL_WHEEL_HI_RES, 120),
    ];
    assert_eq!(
        run(&mut state, Some(&settings), &events, &|_| panic!(
            "consumed thumb"
        )),
        [axis(A::REL_HWHEEL_HI_RES, 120), axis(A::REL_HWHEEL, 1)]
    );
}

#[test]
fn legacy_and_hi_res_wheels_advertise_and_emit_matching_resolutions() {
    use RelativeAxisCode as A;
    for hires in [false, true] {
        let mut native = [A::REL_X, A::REL_Y, A::REL_WHEEL]
            .into_iter()
            .collect::<evdev::AttributeSet<_>>();
        if hires {
            native.insert(A::REL_WHEEL_HI_RES);
        }
        let axes = output_axes(&native);
        assert!(native.iter().all(|axis| axes.contains(axis)));
        assert!(axes.contains(A::REL_HWHEEL));
        assert_eq!(axes.contains(A::REL_WHEEL_HI_RES), hires);
        assert_eq!(axes.contains(A::REL_HWHEEL_HI_RES), hires);
        let mut state = Pointing::new(hires);
        let up = axis(A::REL_WHEEL, 1);
        assert_eq!(run(&mut state, None, &[up], &through), [up]);
        let settings = Arc::new(HostPointerSettings {
            horizontal_button: Some(HostThumbButton::Back),
            scroll_speed: HostSpeed::try_from(50).unwrap(),
            ..Default::default()
        });
        for (fine, coarse, down) in [
            (A::REL_WHEEL_HI_RES, A::REL_WHEEL, false),
            (A::REL_HWHEEL_HI_RES, A::REL_HWHEEL, true),
        ] {
            if down {
                assert!(
                    run(
                        &mut state,
                        Some(&settings),
                        &[key(KeyCode::BTN_SIDE, 1)],
                        &through
                    )
                    .is_empty()
                );
            }
            let mut expected = Vec::new();
            if hires {
                expected.push(axis(fine, 60));
            }
            assert_eq!(run(&mut state, Some(&settings), &[up], &through), expected);
            expected.push(axis(coarse, 1));
            assert_eq!(run(&mut state, Some(&settings), &[up], &through), expected);
        }
    }
}

#[test]
fn a_stationary_modifier_taps_the_native_button_or_its_mapping_once() {
    let settings = Arc::new(HostPointerSettings {
        precision_button: Some(HostThumbButton::Forward),
        ..Default::default()
    });
    let down = key(KeyCode::BTN_EXTRA, 1);
    let up = key(KeyCode::BTN_EXTRA, 0);
    let mut state = Pointing::new(true);
    assert!(run(&mut state, Some(&settings), &[down], &through).is_empty());
    assert_eq!(
        run(&mut state, Some(&settings), &[up], &through),
        [down, sync(), up]
    );

    let seen = std::cell::RefCell::new(Vec::new());
    assert!(
        run(&mut state, Some(&settings), &[down, up], &|event| {
            if let HookEvent::Mouse(MouseEvent::Button {
                id: ButtonId::Forward,
                pressed,
                ..
            }) = event
            {
                seen.borrow_mut().push(pressed);
            }
            EventDisposition::Suppress
        })
        .is_empty()
    );
    assert_eq!(*seen.borrow(), [true, false]);
}

#[test]
fn wheel_scaling_uses_one_stream_and_one_detent_per_120_emitted_units() {
    use RelativeAxisCode as A;
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        scroll_speed: HostSpeed::try_from(50).unwrap(),
        reverse_scroll: true,
        horizontal_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let mut run = |events: &[InputEvent]| run(&mut state, Some(&settings), events, &through);
    let tick = [axis(A::REL_WHEEL, 1), axis(A::REL_WHEEL_HI_RES, 120)];
    assert_eq!(run(&tick), [axis(A::REL_WHEEL_HI_RES, -60)]);
    assert!(run(&[key(KeyCode::BTN_SIDE, 1)]).is_empty());
    assert_eq!(run(&tick), [axis(A::REL_HWHEEL_HI_RES, -60)]);
    assert_eq!(
        run(&[axis(A::REL_WHEEL, 1)]),
        [axis(A::REL_HWHEEL_HI_RES, -60), axis(A::REL_HWHEEL, -1)]
    );
    assert!(run(&[key(KeyCode::BTN_SIDE, 0)]).is_empty());
    assert_eq!(
        run(&tick),
        [axis(A::REL_WHEEL_HI_RES, -60), axis(A::REL_WHEEL, -1)]
    );
}

#[test]
fn fractions_cancel_across_directions_without_crossing_readers_or_axes() {
    use RelativeAxisCode as A;
    let settings = Arc::new(HostPointerSettings {
        scroll_speed: HostSpeed::try_from(25).unwrap(),
        horizontal_button: Some(HostThumbButton::Forward),
        ..Default::default()
    });
    let mut first = Pointing::new(true);
    let mut second = Pointing::new(true);
    let read =
        |state: &mut Pointing, events: &[InputEvent]| run(state, Some(&settings), events, &through);
    // First reader's three positive quarters cannot make a count on another reader or axis.
    assert!(read(&mut first, &[axis(A::REL_WHEEL_HI_RES, 3)]).is_empty());
    assert!(read(&mut second, &[axis(A::REL_WHEEL_HI_RES, 1)]).is_empty());
    assert!(
        read(
            &mut first,
            &[
                key(KeyCode::BTN_EXTRA, 1),
                axis(A::REL_WHEEL_HI_RES, 1),
                key(KeyCode::BTN_EXTRA, 0)
            ]
        )
        .is_empty()
    );
    assert!(read(&mut first, &[axis(A::REL_WHEEL_HI_RES, -3)]).is_empty());
    assert_eq!(
        read(&mut first, &[axis(A::REL_WHEEL_HI_RES, -4)]),
        [axis(A::REL_WHEEL_HI_RES, -1)]
    );
    assert_eq!(
        read(&mut second, &[axis(A::REL_WHEEL_HI_RES, 3)]),
        [axis(A::REL_WHEEL_HI_RES, 1)]
    );
}

#[test]
fn switching_axes_mid_detent_never_counts_horizontal_travel_as_vertical() {
    use RelativeAxisCode as A;
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        horizontal_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let half_horizontal = [
        key(KeyCode::BTN_SIDE, 1),
        axis(A::REL_WHEEL_HI_RES, 60),
        key(KeyCode::BTN_SIDE, 0),
    ];
    let half_vertical = [axis(A::REL_WHEEL_HI_RES, 60), axis(A::REL_WHEEL, 1)];
    for round in 0..2 {
        for (report, fine, coarse) in [
            (&half_horizontal[..], A::REL_HWHEEL_HI_RES, A::REL_HWHEEL),
            (&half_vertical[..], A::REL_WHEEL_HI_RES, A::REL_WHEEL),
        ] {
            let mut expected = vec![axis(fine, 60)];
            if round == 1 {
                expected.push(axis(coarse, 1));
            }
            assert_eq!(run(&mut state, Some(&settings), report, &through), expected);
        }
    }
}

#[test]
fn a_precision_hold_and_fraction_survive_between_reports_with_the_same_snapshot() {
    use RelativeAxisCode as A;
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        precision_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let retained = Arc::clone(&settings);
    let unexpected = |_| panic!("a precision hold fired its thumb");
    assert!(
        run(
            &mut state,
            Some(&settings),
            &[key(KeyCode::BTN_SIDE, 1), axis(A::REL_X, 1)],
            &unexpected
        )
        .is_empty()
    );
    assert_eq!(
        run(
            &mut state,
            Some(&retained),
            &[
                axis(A::REL_X, 1),
                key(KeyCode::BTN_SIDE, 0),
                axis(A::REL_X, 1)
            ],
            &unexpected
        ),
        [axis(A::REL_X, 1), axis(A::REL_X, 1)]
    );
}

#[test]
fn changing_or_losing_the_profile_discards_a_pending_tap_and_carry() {
    let old = Arc::new(HostPointerSettings {
        pointer_speed: HostSpeed::try_from(50).unwrap(),
        precision_button: Some(HostThumbButton::Back),
        ..Default::default()
    });
    let new_profile = Arc::new(*old);
    for replacement in [None, Some(&new_profile)] {
        let mut state = Pointing::new(true);
        let x = RelativeAxisCode::REL_X;
        assert!(
            run(
                &mut state,
                Some(&old),
                &[axis(x, 1), key(KeyCode::BTN_SIDE, 1)],
                &through
            )
            .is_empty()
        );
        assert!(
            run(
                &mut state,
                replacement,
                &[key(KeyCode::BTN_SIDE, 0)],
                &|_| panic!("stale tap")
            )
            .is_empty()
        );
        assert_eq!(run(&mut state, None, &[axis(x, 1)], &through), [axis(x, 1)]);
    }
}

#[test]
fn the_same_thumb_can_use_both_modes_and_extreme_deltas_are_bounded() {
    use RelativeAxisCode as A;
    let mut state = Pointing::new(true);
    let settings = Arc::new(HostPointerSettings {
        pointer_speed: HostSpeed::try_from(300).unwrap(),
        precision_button: Some(HostThumbButton::Forward),
        horizontal_button: Some(HostThumbButton::Forward),
        reverse_scroll: true,
        ..Default::default()
    });
    let events = [
        key(KeyCode::BTN_EXTRA, 1),
        axis(A::REL_X, i32::MAX),
        axis(A::REL_Y, i32::MIN),
        axis(A::REL_WHEEL_HI_RES, i32::MIN),
        key(KeyCode::BTN_EXTRA, 0),
    ];
    assert_eq!(
        run(&mut state, Some(&settings), &events, &|_| panic!(
            "consumed thumb"
        )),
        [
            axis(A::REL_X, i32::MAX),
            axis(A::REL_Y, i32::MIN),
            axis(A::REL_HWHEEL_HI_RES, i32::MAX),
            axis(A::REL_HWHEEL, i32::MAX / 120)
        ]
    );
}

#[test]
fn only_middle_back_forward_can_be_suppressed() {
    let source = EventDevice {
        host_mouse: Some("stable:test-mouse".into()),
        ..EventDevice::default()
    };
    for (key, button) in [
        (KeyCode::BTN_MIDDLE, ButtonId::MiddleClick),
        (KeyCode::BTN_SIDE, ButtonId::Back),
        (KeyCode::BTN_EXTRA, ButtonId::Forward),
    ] {
        for value in [1, 0] {
            let event = InputEvent::new(EventType::KEY.0, key.0, value);
            assert!(forward(event, &source, &|received| {
                    assert!(matches!(received, HookEvent::Mouse(MouseEvent::Button { id, pressed, device: Some(ref d), .. }) if id == button && pressed == (value == 1) && d == &source));
                    EventDisposition::Suppress
                }).is_none());
            assert_eq!(
                forward(event, &source, &|_| EventDisposition::PassThrough),
                Some(event)
            );
        }
    }
    for event in [
        InputEvent::new(EventType::KEY.0, KeyCode::BTN_LEFT.0, 1),
        InputEvent::new(EventType::KEY.0, KeyCode::BTN_RIGHT.0, 0),
        InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, -5),
        InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_WHEEL.0, -1),
        InputEvent::new(
            EventType::RELATIVE.0,
            RelativeAxisCode::REL_WHEEL_HI_RES.0,
            -120,
        ),
    ] {
        assert_eq!(
            forward(event, &source, &|_| panic!(
                "native input consulted button bindings"
            )),
            Some(event)
        );
    }
}
