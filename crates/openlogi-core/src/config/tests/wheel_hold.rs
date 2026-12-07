//! Wheel-hold mode as a per-button shape: what switching it keeps, and the
//! buttons it applies to.
use super::*;
use crate::binding::{LongPressBinding, WheelHoldBinding};

const KEY: &str = "2b042";

fn wheel_hold(click: Action) -> Binding {
    Binding::WheelHold(WheelHoldBinding::horizontal_scroll(click))
}

#[test]
fn no_button_holds_the_wheel_by_default() {
    let cfg = Config::default();
    for button in ButtonId::ALL {
        assert!(!cfg.is_wheel_hold(KEY, button), "{button:?}");
    }
}

#[test]
fn turning_wheel_hold_on_keeps_the_click_action() {
    let mut cfg = Config::default();
    cfg.set_binding(KEY, ButtonId::Back, Binding::Single(Action::Copy));

    cfg.set_wheel_hold(KEY, ButtonId::Back, true);

    assert!(cfg.is_wheel_hold(KEY, ButtonId::Back));
    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Back),
        Some(&wheel_hold(Action::Copy))
    );
}

#[test]
fn an_unbound_button_holds_the_wheel_with_its_default_click() {
    let mut cfg = Config::default();

    cfg.set_wheel_hold(KEY, ButtonId::Forward, true);

    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Forward),
        Some(&wheel_hold(default_binding(ButtonId::Forward)))
    );
}

#[test]
fn turning_wheel_hold_off_keeps_the_click_as_a_single_action() {
    let mut cfg = Config::default();
    cfg.set_binding(KEY, ButtonId::Back, wheel_hold(Action::Paste));

    cfg.set_wheel_hold(KEY, ButtonId::Back, false);

    assert!(!cfg.is_wheel_hold(KEY, ButtonId::Back));
    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Back),
        Some(&Binding::Single(Action::Paste))
    );
}

#[test]
fn turning_wheel_hold_off_leaves_a_button_without_it_untouched() {
    let mut cfg = Config::default();
    cfg.set_binding(
        KEY,
        ButtonId::Back,
        Binding::LongPress(LongPressBinding::new(Action::Copy, Action::Paste)),
    );

    cfg.set_wheel_hold(KEY, ButtonId::Back, false);
    cfg.set_wheel_hold("absent", ButtonId::Back, false);

    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Back),
        Some(&Binding::LongPress(LongPressBinding::new(
            Action::Copy,
            Action::Paste
        )))
    );
    assert!(!cfg.devices.contains_key("absent"));
}

#[test]
fn a_long_press_keeps_its_short_action_as_the_click() {
    let mut cfg = Config::default();
    cfg.set_binding(
        KEY,
        ButtonId::Back,
        Binding::LongPress(LongPressBinding::new(Action::Copy, Action::Paste)),
    );

    cfg.set_wheel_hold(KEY, ButtonId::Back, true);

    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Back),
        Some(&wheel_hold(Action::Copy))
    );
}

#[test]
fn wheel_hold_takes_a_button_out_of_gesture_mode_and_keeps_its_arms() {
    let mut cfg = Config::default();
    cfg.set_binding(KEY, ButtonId::Back, Binding::Single(Action::Paste));
    cfg.set_gesture_direction(KEY, ButtonId::Back, GestureDirection::Up, Action::Copy);
    assert!(cfg.is_gesture_mode(KEY, ButtonId::Back));

    cfg.set_wheel_hold(KEY, ButtonId::Back, true);

    assert!(!cfg.is_gesture_mode(KEY, ButtonId::Back));
    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::Back),
        Some(&wheel_hold(Action::Paste)),
        "the gesture map's Click becomes the press"
    );

    cfg.set_gesture_mode(KEY, ButtonId::Back, true);

    assert!(!cfg.is_wheel_hold(KEY, ButtonId::Back));
    match cfg.stored_bindings(KEY).get(&ButtonId::Back) {
        Some(Binding::Gesture(map)) => {
            assert_eq!(map.get(&GestureDirection::Up), Some(&Action::Copy));
            assert_eq!(map.get(&GestureDirection::Click), Some(&Action::Paste));
        }
        other => panic!("expected the stashed gesture map back, got {other:?}"),
    }
}

#[test]
fn only_back_and_forward_hold_the_wheel() {
    let eligible: Vec<ButtonId> = ButtonId::ALL
        .into_iter()
        .filter(|button| button.supports_wheel_hold())
        .collect();
    assert_eq!(eligible, [ButtonId::Back, ButtonId::Forward]);
    assert!(!ButtonId::control(0x00c3).supports_wheel_hold());

    let mut cfg = Config::default();
    cfg.set_binding(KEY, ButtonId::MiddleClick, Binding::Single(Action::Copy));
    for button in ButtonId::ALL
        .into_iter()
        .filter(|button| !button.supports_wheel_hold())
    {
        cfg.set_wheel_hold(KEY, button, true);
        assert!(!cfg.is_wheel_hold(KEY, button), "{button:?}");
    }
    assert_eq!(
        cfg.stored_bindings(KEY).get(&ButtonId::MiddleClick),
        Some(&Binding::Single(Action::Copy))
    );
}

#[test]
fn v12_protoarc_horizontal_hold_moves_to_the_binding_only_on_its_own_mouse() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    let source = r#"schema_version = 12
[devices.mouse.identity]
display_name = "ProtoArc"
kind = "mouse"
driver_id = "protoarc-em11-nl"
[devices.mouse.host_pointer]
horizontal_button = "back"
precision_button = "forward"
[devices.mouse.bindings]
Back = "Copy"
[devices.long.identity]
display_name = "ProtoArc"
kind = "mouse"
driver_id = "protoarc-em11-nl"
[devices.long.host_pointer]
horizontal_button = "back"
[devices.long.bindings]
Back = { short = "Copy", long = "Paste" }
[devices."raw:25a7:faa0:0001:0002:serial:example".host_pointer]
horizontal_button = "forward"
[devices.logitech.identity]
display_name = "Lift"
kind = "mouse"
[devices.logitech.host_pointer]
horizontal_button = "back"
"#;
    let capabilities = toml::Value::try_from(crate::device::Capabilities::default()).unwrap();
    let source = source.replace(
        "kind = \"mouse\"",
        &format!("kind = \"mouse\"\ncapabilities = {capabilities}"),
    );
    std::fs::write(&path, source).unwrap();
    let config = Config::load_from_path(&path).unwrap();
    assert_eq!(
        config.stored_bindings("mouse").get(&ButtonId::Back),
        Some(&wheel_hold(Action::Copy))
    );
    assert_eq!(config.devices["mouse"].host_pointer.horizontal_button, None);
    assert_eq!(
        config.devices["mouse"].host_pointer.precision_button,
        Some(crate::config::HostThumbButton::Forward)
    );
    assert!(matches!(
        config.stored_bindings("long").get(&ButtonId::Back),
        Some(Binding::LongPress(_))
    ));
    assert!(config.is_wheel_hold("raw:25a7:faa0:0001:0002:serial:example", ButtonId::Forward));
    assert!(!config.is_wheel_hold("logitech", ButtonId::Back));
}

#[test]
fn protoarc_pointer_holds_yield_to_exclusive_bindings_on_only_that_button() {
    use crate::config::HostThumbButton;
    let key = "raw:25a7:faa0:0001:0002:serial:fixture";
    let back = ButtonId::Back;
    let forward = ButtonId::Forward;
    let mut config = Config::default();
    for binding in [
        Binding::Single(Action::ShowActionsRing),
        Binding::Single(Action::DpiShift),
        Binding::LongPress(LongPressBinding::new(Action::Copy, Action::Paste)),
        Binding::Gesture(std::collections::BTreeMap::from([(
            GestureDirection::Click,
            Action::Copy,
        )])),
    ] {
        config.set_binding(key, back, Binding::Single(Action::Copy));
        config.set_wheel_hold(key, back, true);
        config.set_wheel_hold(key, forward, true);
        config
            .devices
            .get_mut(key)
            .unwrap()
            .host_pointer
            .precision_button = Some(HostThumbButton::Back);
        config.set_binding(key, back, binding.clone());
        config.set_wheel_hold(key, back, true);
        assert_eq!(config.stored_bindings(key).get(&back), Some(&binding));
        assert!(!config.is_wheel_hold(key, back));
        assert!(config.is_wheel_hold(key, forward));
        assert_eq!(config.devices[key].host_pointer.precision_button, None);
    }
    config.set_binding(key, back, wheel_hold(Action::ShowActionsRing));
    assert_eq!(
        config.stored_bindings(key)[&back],
        Binding::Single(Action::ShowActionsRing)
    );
    config.set_binding(key, back, Binding::Single(Action::Copy));
    config.set_wheel_hold(key, back, true);
    config
        .devices
        .get_mut(key)
        .unwrap()
        .host_pointer
        .precision_button = Some(HostThumbButton::Back);
    config.set_per_app_binding(key, "org.test.App", back, Some(Action::ShowActionsRing));
    assert!(config.is_wheel_hold(key, back));
    assert_eq!(
        config.devices[key].host_pointer.precision_button,
        Some(HostThumbButton::Back)
    );
    config.set_gesture_mode(key, back, true);
    assert!(config.is_gesture_mode(key, back));
    assert_eq!(config.devices[key].host_pointer.precision_button, None);
}

#[test]
fn hand_authored_protoarc_hold_conflicts_keep_the_held_action_after_loading() {
    use crate::config::HostThumbButton;
    let key = "raw:25a7:faa0:0001:0002:serial:fixture";
    let mut config = Config::default();
    let device = config.devices.entry(key.to_owned()).or_default();
    device
        .bindings
        .insert(ButtonId::Back, wheel_hold(Action::ShowActionsRing));
    device.host_pointer.precision_button = Some(HostThumbButton::Back);
    device.host_pointer.horizontal_button = Some(HostThumbButton::Back);
    assert!(!config.is_wheel_hold(key, ButtonId::Back));
    let config = write_and_read(&config);
    assert_eq!(
        config.devices[key].bindings[&ButtonId::Back],
        Binding::Single(Action::ShowActionsRing)
    );
    assert_eq!(config.devices[key].host_pointer.precision_button, None);
    assert_eq!(config.devices[key].host_pointer.horizontal_button, None);
}
