//! Physical reports and the exact uinput frames the host driver returns.

use super::*;
use crate::MouseEvent;
use evdev::EventType;
use openlogi_core::config::{HostSpeed, PrecisionSpeed};

#[test]
fn opted_in_wheel_coasts_only_for_its_reader_and_stops_on_a_click_or_profile_change() {
    use openlogi_core::config::MomentumScrolling;
    use std::time::Duration;
    let t = Instant::now();
    let source = EventDevice {
        host_mouse: Some("stable:fixture".into()),
        ..Default::default()
    };
    let mut profile: crate::HostMouseProfile = Arc::new(HostPointerSettings::default()).into();
    profile.momentum = MomentumScrolling {
        enabled: true,
        ..Default::default()
    }
    .resolve();
    let mut state = Pointing::new(true);
    let mut native = Pointing::new(true);
    let report = [
        axis(RelativeAxisCode::REL_WHEEL, 1),
        axis(RelativeAxisCode::REL_WHEEL_HI_RES, 120),
    ];
    let mut out = Vec::new();
    let mut flick = |state: &mut Pointing, profile: Option<crate::HostMouseProfile>, start| {
        for elapsed in [0, 20, 40] {
            out.clear();
            state.report(
                profile.clone(),
                &report,
                start + Duration::from_millis(elapsed),
                &source,
                &through,
                &mut out,
            );
            let highs: i32 = out
                .iter()
                .filter_map(|event| match WheelEvent::try_from(*event) {
                    Ok(WheelEvent::HiRes(WheelAxis::Vertical, units)) => Some(units),
                    _ => None,
                })
                .sum();
            assert_eq!(
                highs, 120,
                "the native tick and its companion describe a single detent"
            );
        }
    };
    flick(&mut state, Some(profile.clone()), t);
    flick(&mut native, None, t);
    assert!(native.glide.deadline().is_none());
    assert!(state.glide.deadline().is_some());
    let start = t + Duration::from_secs(1);
    flick(&mut state, Some(profile.clone()), start);
    let next = state.glide.deadline().unwrap();
    let mut extra = Vec::new();
    state.step_glide(next, &mut extra);
    assert!(!extra.is_empty());
    state.report(
        Some(profile.clone()),
        &[key(KeyCode::BTN_LEFT, 1)],
        next,
        &source,
        &through,
        &mut extra,
    );
    assert!(state.glide.deadline().is_none());
    flick(&mut state, Some(profile), t + Duration::from_secs(2));
    state.update(None);
    assert!(state.glide.deadline().is_none());
}

#[test]
fn redirected_wheel_is_horizontal_without_starting_a_vertical_glide() {
    use openlogi_core::config::MomentumScrolling;
    use std::time::Duration;
    let source = EventDevice::default();
    let settings = HostPointerSettings {
        horizontal_button: Some(HostThumbButton::Back),
        ..Default::default()
    };
    let mut profile: crate::HostMouseProfile = Arc::new(settings).into();
    profile.momentum = MomentumScrolling {
        enabled: true,
        pixels_per_notch: 52,
        ..Default::default()
    }
    .resolve();
    let mut state = Pointing::new(false);
    let mut out = Vec::new();
    let t = Instant::now();
    state.report(
        Some(profile.clone()),
        &[key(KeyCode::BTN_SIDE, 1)],
        t,
        &source,
        &through,
        &mut out,
    );
    for ms in [10, 30, 50] {
        state.report(
            Some(profile.clone()),
            &[axis(RelativeAxisCode::REL_WHEEL, 1)],
            t + Duration::from_millis(ms),
            &source,
            &through,
            &mut out,
        );
    }
    assert_eq!(out, vec![axis(RelativeAxisCode::REL_HWHEEL, 1); 3]);
    assert!(state.glide.deadline().is_none());
}

fn axis(code: RelativeAxisCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::RELATIVE.0, code.0, value)
}

fn key(code: KeyCode, value: i32) -> InputEvent {
    InputEvent::new(EventType::KEY.0, code.0, value)
}

fn through(_: HookEvent) -> EventDisposition {
    EventDisposition::PassThrough
}

#[test]
fn recovery_preserves_a_native_hold_and_accepts_a_new_down_already_in_the_raw_batch() {
    use std::cell::RefCell;
    let (middle, back, forward) = (KeyCode::BTN_MIDDLE, KeyCode::BTN_SIDE, KeyCode::BTN_EXTRA);
    let mut reader = Reader::new(true);
    reader.native_down.extend([middle, back]);
    let physical: AttributeSet<_> = [middle, back, forward].into_iter().collect();
    reader.reconcile(&physical);
    assert!(reader.output.is_empty());
    let edges = RefCell::new(Vec::new());
    let out = run(
        &mut reader.pointing,
        None,
        &[key(middle, 0), key(back, 1), key(back, 0), key(forward, 0)],
        &|event| {
            if let HookEvent::Mouse(MouseEvent::Button { id, pressed, .. }) = event {
                edges.borrow_mut().push((id, pressed));
            }
            EventDisposition::Suppress
        },
    );
    assert_eq!(
        *edges.borrow(),
        [(ButtonId::Back, true), (ButtonId::Back, false)]
    );
    assert_eq!(out, [key(middle, 0), key(back, 0), sync()]);
}

#[test]
fn a_raw_overrun_cancels_the_press_and_discards_input_through_the_next_report() {
    use openlogi_core::binding::{Action, Binding};
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    let profile = HostMouseProfile {
        buttons: HostMouseButtons::from_bindings(&BTreeMap::from([
            (ButtonId::Back, Binding::Gesture(BTreeMap::new())),
            (ButtonId::Forward, Binding::Single(Action::ShowActionsRing)),
        ])),
        ..Arc::new(HostPointerSettings::default()).into()
    };
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let callbacks = Callbacks {
        pointing: Box::new(move |_| Some(profile.clone())),
        event: Box::new(move |event| {
            log.lock().unwrap().push(event);
            EventDisposition::Suppress
        }),
    };
    let source = EventDevice {
        host_mouse: Some("fixture:overrun".into()),
        ..Default::default()
    };
    let mut reader = Reader::new(true);
    let mut step = |events: &[InputEvent]| {
        let mut output = Vec::new();
        for &event in events {
            assert!(
                reader
                    .event(
                        event,
                        Instant::now(),
                        &source,
                        &callbacks,
                        || Ok([KeyCode::BTN_RIGHT, KeyCode::BTN_SIDE]
                            .into_iter()
                            .collect()),
                        |report| {
                            output.append(report);
                            ControlFlow::Continue(())
                        }
                    )
                    .unwrap()
                    .is_continue()
            );
        }
        output
    };
    let dropped = InputEvent::new(
        EventType::SYNCHRONIZATION.0,
        SynchronizationCode::SYN_DROPPED.0,
        0,
    );
    let left = KeyCode::BTN_LEFT;
    let right = KeyCode::BTN_RIGHT;
    let back = KeyCode::BTN_SIDE;
    let ring = KeyCode::BTN_EXTRA;
    assert_eq!(
        step(&[key(left, 1), key(back, 1), key(ring, 1), sync()]),
        [key(left, 1)]
    );
    assert_eq!(seen.lock().unwrap().len(), 2);
    seen.lock().unwrap().clear();
    // The gap may end in a later read. Its relative deltas and button edges
    // have no reliable initiating press. The kernel now reports Right + Back.
    assert!(step(&[axis(RelativeAxisCode::REL_X, 500), dropped, key(ring, 0)]).is_empty());
    assert!(matches!(
        seen.lock().unwrap().as_slice(),
        [HookEvent::MouseReaderStopped]
    ));
    assert_eq!(
        step(&[key(ring, 1), axis(RelativeAxisCode::REL_Y, -500), sync()]),
        [key(left, 0), key(right, 1)]
    );
    assert_eq!(seen.lock().unwrap().len(), 1);
    assert_eq!(
        step(&[key(back, 0), key(right, 0), sync()]),
        [key(right, 0)]
    );
    assert_eq!(
        seen.lock().unwrap().len(),
        1,
        "an uncertain release must not complete a gesture"
    );
    assert!(step(&[key(ring, 1), key(ring, 0), sync()]).is_empty());
    assert!(matches!(
        seen.lock().unwrap().as_slice(),
        [
            HookEvent::MouseReaderStopped,
            HookEvent::Mouse(MouseEvent::Button {
                id: ButtonId::Forward,
                pressed: true,
                ..
            }),
            HookEvent::Mouse(MouseEvent::Button {
                id: ButtonId::Forward,
                pressed: false,
                ..
            })
        ]
    ));
}

fn run(
    state: &mut Pointing,
    settings: Option<&Arc<HostPointerSettings>>,
    events: &[InputEvent],
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) -> Vec<InputEvent> {
    run_profile(state, settings.cloned().map(Into::into), events, cb)
}

fn run_profile(
    state: &mut Pointing,
    profile: Option<crate::HostMouseProfile>,
    events: &[InputEvent],
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) -> Vec<InputEvent> {
    let source = EventDevice {
        host_mouse: Some("stable:test-mouse".into()),
        ..EventDevice::default()
    };
    let mut out = Vec::new();
    state.report(profile, events, Instant::now(), &source, cb, &mut out);
    out
}

#[test]
fn held_bindings_own_real_edges_and_gestures_observe_raw_paired_motion() {
    use openlogi_core::binding::{Action, Binding, LongPressBinding};
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    for binding in [
        Binding::Gesture(BTreeMap::new()),
        Binding::Single(Action::ShowActionsRing),
        Binding::Single(Action::HoldShortcut("Ctrl+X".parse().unwrap())),
        Binding::LongPress(LongPressBinding::new(Action::Copy, Action::Paste)),
    ] {
        let gesture = binding.is_gesture();
        let profile = crate::HostMouseProfile {
            momentum: None,
            precision_latched: false,
            pointing: Arc::new(HostPointerSettings {
                precision_button: Some(HostThumbButton::Back),
                horizontal_button: Some(HostThumbButton::Back),
                ..Default::default()
            }),
            buttons: crate::HostMouseButtons::from_bindings(&BTreeMap::from([(
                ButtonId::Back,
                binding,
            )])),
        };
        let mut state = Pointing::new(true);
        let seen = RefCell::new(Vec::new());
        let cb = |event| {
            seen.borrow_mut().push(event);
            EventDisposition::Suppress
        };
        let motion = [
            axis(RelativeAxisCode::REL_X, 40),
            axis(RelativeAxisCode::REL_Y, -30),
        ];
        assert!(
            run_profile(
                &mut state,
                Some(profile.clone()),
                &[key(KeyCode::BTN_SIDE, 1)],
                &cb
            )
            .is_empty()
        );
        assert!(matches!(
            seen.borrow_mut().pop(),
            Some(HookEvent::Mouse(MouseEvent::Button { pressed: true, .. }))
        ));
        let mut release = motion.to_vec();
        release.push(key(KeyCode::BTN_SIDE, 0));
        assert_eq!(
            run_profile(&mut state, Some(profile), &release, &cb),
            motion
        );
        assert!(matches!(
            seen.borrow_mut().pop(),
            Some(HookEvent::Mouse(MouseEvent::Button { pressed: false, .. }))
        ));
        if gesture {
            assert!(
                matches!(seen.borrow_mut().pop(), Some(HookEvent::HostMouseMotion { identity, delta: [40,-30] }) if identity.as_ref() == "stable:test-mouse")
            );
        }
        assert!(seen.borrow().is_empty());
    }
}

#[test]
fn both_wheel_hold_bindings_consume_their_own_turn_and_preserve_an_unused_tap() {
    use RelativeAxisCode as A;
    use openlogi_core::binding::{Action, Binding, WheelHoldBinding};
    use std::collections::BTreeMap;
    let wheel = Binding::WheelHold(WheelHoldBinding::horizontal_scroll(Action::Copy));
    let profile = crate::HostMouseProfile {
        momentum: None,
        precision_latched: false,
        pointing: Arc::default(),
        buttons: crate::HostMouseButtons::from_bindings(&BTreeMap::from([
            (ButtonId::Back, wheel.clone()),
            (ButtonId::Forward, wheel),
        ])),
    };
    let mut state = Pointing::new(true);
    for keys in [
        &[KeyCode::BTN_SIDE][..],
        &[KeyCode::BTN_EXTRA],
        &[KeyCode::BTN_SIDE, KeyCode::BTN_EXTRA],
    ] {
        let mut input: Vec<_> = keys.iter().map(|&button| key(button, 1)).collect();
        input.extend([axis(A::REL_WHEEL, 1), axis(A::REL_WHEEL_HI_RES, 120)]);
        input.extend(keys.iter().map(|&button| key(button, 0)));
        assert_eq!(
            run_profile(&mut state, Some(profile.clone()), &input, &|_| panic!(
                "a scrolled binding clicked"
            )),
            [axis(A::REL_HWHEEL_HI_RES, 120), axis(A::REL_HWHEEL, 1)]
        );
    }
    assert_eq!(
        run_profile(
            &mut state,
            Some(profile),
            &[key(KeyCode::BTN_SIDE, 1), key(KeyCode::BTN_SIDE, 0)],
            &through
        ),
        [key(KeyCode::BTN_SIDE, 1), sync(), key(KeyCode::BTN_SIDE, 0)]
    );
}

#[test]
fn latched_precision_applies_to_neutral_motion_and_still_consumes_its_held_thumb() {
    let mut state = Pointing::new(true);
    let mut profile = crate::HostMouseProfile::from(Arc::new(HostPointerSettings::default()));
    profile.precision_latched = true;
    let x = RelativeAxisCode::REL_X;
    let precision = i32::from(profile.pointing.precision_speed.percent());
    assert_eq!(
        run_profile(&mut state, Some(profile.clone()), &[axis(x, 100)], &through),
        [axis(x, precision)]
    );
    profile.pointing = Arc::new(HostPointerSettings {
        precision_button: Some(HostThumbButton::Back),
        ..*profile.pointing
    });
    assert_eq!(
        run_profile(
            &mut state,
            Some(profile),
            &[
                key(KeyCode::BTN_SIDE, 1),
                axis(x, 100),
                key(KeyCode::BTN_SIDE, 0)
            ],
            &|_| panic!("used thumb emitted a tap")
        ),
        [axis(x, precision)]
    );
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

#[test]
fn calibrated_host_motion_retains_fraction_across_reports_and_precision() {
    use openlogi_core::config::{HostEffectiveDpi, HostSensorDpi};
    let mut profile = HostPointerSettings {
        pointer_speed: HostSpeed::try_from(200).unwrap(),
        precision_button: Some(HostThumbButton::Forward),
        ..Default::default()
    };
    profile.set_sensor_dpi(Some(HostSensorDpi::try_from(1600).unwrap()));
    profile.calibration.as_mut().unwrap().effective_dpi = HostEffectiveDpi::try_from(500).unwrap();
    let profile = Arc::new(profile);
    let mut native = *profile;
    native.calibration.as_mut().unwrap().effective_dpi = HostEffectiveDpi::try_from(1600).unwrap();
    let raw = [
        axis(RelativeAxisCode::REL_X, 23),
        axis(RelativeAxisCode::REL_Y, -71),
    ];
    assert_eq!(
        run(
            &mut Pointing::new(true),
            Some(&Arc::new(native)),
            &raw,
            &through
        ),
        raw
    );
    let mut state = Pointing::new(true);
    let x = RelativeAxisCode::REL_X;
    let y = RelativeAxisCode::REL_Y;
    let sums = |state: &mut Pointing, count| {
        let mut output = [0, 0];
        for _ in 0..count {
            for event in run(state, Some(&profile), &[axis(x, 1), axis(y, -1)], &through) {
                output[usize::from(event.code() == y.0)] += event.value();
            }
        }
        output
    };
    assert_eq!(sums(&mut state, 32), [10, -10]);
    run(
        &mut state,
        Some(&profile),
        &[key(KeyCode::BTN_EXTRA, 1)],
        &through,
    );
    assert_eq!(sums(&mut state, 32), [5, -5]);
    run(
        &mut state,
        Some(&profile),
        &[key(KeyCode::BTN_EXTRA, 0)],
        &through,
    );
    assert_eq!(sums(&mut state, 32), [10, -10]);
}
