//! Building the device list and picking the capture target.

use super::*;

fn raw_light_dev(key: &str) -> AgentDevice {
    AgentDevice {
        config_key: key.to_string(),
        model_key: "Litra Glow".to_string(),
        route: Some(DeviceRoute::RawHid {
            vendor_id: 0x046d,
            product_id: 0xc900,
            usage_page: 0xff43,
            usage_id: 0x0202,
            identity: "serial:glow-1".to_string(),
        }),
        slot: DIRECT_DEVICE_INDEX,
        serial: Some("glow-1".to_string()),
        unit_id: [0; 4],
        capabilities: None,
        kind: DeviceKind::Light,
        light_capabilities: Some(openlogi_core::device::LightCapabilities {
            power: true,
            ..openlogi_core::device::LightCapabilities::default()
        }),
        online: true,
        settings_revision: 0,
        codename: None,
        battery: None,
    }
}

fn direct_inventory_state(
    product_id: u16,
    serial_number: Option<&str>,
    unit_id: [u8; 4],
    online: bool,
) -> DeviceInventory {
    DeviceInventory {
        receiver: ReceiverInfo {
            name: "MX Master 3S".to_string(),
            vendor_id: 0x046d,
            product_id,
            unique_id: None,
        },
        paired: vec![PairedDevice {
            slot: DIRECT_DEVICE_INDEX,
            codename: Some("MX Master 3S".to_string()),
            wpid: None,
            kind: DeviceKind::Mouse,
            online,
            battery: None,
            model_info: Some(DeviceModelInfo {
                entity_count: 1,
                serial_number: serial_number.map(str::to_string),
                unit_id,
                transports: DeviceTransports::default(),
                model_ids: [product_id, 0, 0],
                extended_model_id: 2,
            }),
            capabilities: Some(Capabilities::presumed_from_kind(DeviceKind::Mouse)),
            settings_revision: 0,
            hidpp10: false,
        }],
    }
}

fn bolt_inventory(unit_id: [u8; 4]) -> DeviceInventory {
    DeviceInventory {
        receiver: ReceiverInfo {
            name: "Bolt Receiver".to_string(),
            vendor_id: 0x046d,
            product_id: 0xc548,
            unique_id: Some("82839805".to_string()),
        },
        paired: vec![PairedDevice {
            slot: 1,
            codename: Some("MX Master 3S".to_string()),
            wpid: None,
            kind: DeviceKind::Mouse,
            online: true,
            battery: None,
            model_info: Some(DeviceModelInfo {
                entity_count: 1,
                serial_number: None,
                unit_id,
                transports: DeviceTransports::default(),
                model_ids: [0xb034, 0, 0],
                extended_model_id: 2,
            }),
            capabilities: Some(Capabilities::presumed_from_kind(DeviceKind::Mouse)),
            settings_revision: 0,
            hidpp10: false,
        }],
    }
}

#[test]
fn build_devices_still_finds_settings_left_under_a_pre_upgrade_receiver_key() {
    // The agent autostarts at login and never adopts a route — only the GUI
    // does, and the GUI is launched by hand. The schema-4 -> 5 migration
    // deliberately does not rename `receiver:` keys, so if this resolved
    // straight to `unit:6be9d300` every receiver-paired device would apply
    // pure defaults from the moment of the upgrade until the user next
    // happened to open the settings window.
    let mut config = Config::default();
    config
        .devices
        .entry("receiver:82839805:slot:1".to_string())
        .or_default()
        .dpi = Some(Dpi::new(3200));

    let devices = build_devices(&config, &[bolt_inventory([0x6b, 0xe9, 0xd3, 0x00])], &[]);
    let device = devices.first().expect("one paired device");
    assert_eq!(device.config_key, "receiver:82839805:slot:1");
    assert_eq!(
        config
            .devices
            .get(device.config_key.as_str())
            .map(|entry| entry.effective_dpi(&stable_id(device).route_key())),
        Some(Some(Dpi::new(3200))),
        "the DPI the agent re-applies on reconnect is still reachable"
    );
}

#[test]
fn build_devices_skips_transient_zero_unit_direct_identity() {
    assert!(build_devices(&Config::default(), &[direct_inventory(None, [0; 4])], &[]).is_empty());

    let devices = build_devices(
        &Config::default(),
        &[direct_inventory(Some("ABC123"), [0; 4])],
        &[],
    );
    assert_eq!(devices.len(), 1);
    // Bare identity, route-independent: the same key the GUI resolves for
    // this device regardless of which route it's reached by.
    assert_eq!(devices[0].config_key, "serial:abc123");
}

fn protoarc_fixture() -> (StandaloneDevice, String) {
    use openlogi_core::hid::host_mouse::{protoarc_address, protoarc_device};
    let address = protoarc_address(
        "0005:25A7:FAA0.0001",
        "ProtoArc EM11 NL",
        Some("02:00:00:00:00:01"),
    )
    .unwrap();
    let mouse = protoarc_device(address);
    let key = DeviceStableId::from_parts(Some(&mouse.route()), DIRECT_DEVICE_INDEX, None, [0; 4])
        .physical_key()
        .unwrap()
        .into_string();
    (mouse, key)
}

#[test]
fn protoarc_pointing_is_scoped_to_the_mouse_and_invalidates_a_changed_tap() {
    use openlogi_core::config::{HostPointerSettings, HostSpeed};
    let (mouse, key) = protoarc_fixture();
    let identity = mouse.address.identity.clone();
    let lift_key = "serial:fixture-lift";
    let lift = direct_inventory_state(0xb031, Some("fixture-lift"), [0; 4], true);
    let settings = HostPointerSettings {
        pointer_speed: HostSpeed::try_from(145).unwrap(),
        ..Default::default()
    };
    let mut config = Config::default();
    config.devices.entry(key.clone()).or_default().host_pointer = settings;
    config
        .devices
        .entry(lift_key.into())
        .or_default()
        .host_pointer
        .reverse_scroll = true;
    config.set_binding(&key, ButtonId::Back, Action::Copy.into());
    let mut orch = orchestrator(config.clone());
    orch.refresh_inventory(&[lift], &[mouse], false);
    let published = |orch: &Orchestrator, key: &str| {
        orch.shared
            .hook_maps
            .read()
            .unwrap()
            .host_mice
            .get(key)
            .map(|mouse| Arc::clone(&mouse.pointing))
    };
    let first = published(&orch, &identity).unwrap();
    assert_eq!(*first, settings);
    assert!(published(&orch, lift_key).is_none());
    for selected in [lift_key, key.as_str()] {
        config.set_selected_device(Some(selected.to_owned()));
        orch.reload_config(config.clone());
        assert!(Arc::ptr_eq(&first, &published(&orch, &identity).unwrap()));
    }
    config.set_binding(&key, ButtonId::Back, Action::Paste.into());
    orch.reload_config(config.clone());
    assert!(!Arc::ptr_eq(&first, &published(&orch, &identity).unwrap()));
    config.set_device_enabled(&key, false);
    orch.reload_config(config);
    assert!(published(&orch, &identity).is_none());
}

#[test]
fn protoarc_glide_publishes_only_an_explicit_device_preference() {
    use openlogi_core::config::MomentumScrolling;
    let (mouse, key) = protoarc_fixture();
    let identity = mouse.address.identity.clone();
    let mut config = Config::default();
    config.app_settings.momentum_scrolling.enabled = true;
    let mut orch = orchestrator(config.clone());
    orch.refresh_inventory(&[], &[mouse], false);
    let published =
        |orch: &Orchestrator| orch.shared.hook_maps.read().unwrap().host_mice[&identity].momentum;
    assert_eq!(published(&orch), None);
    let chosen = MomentumScrolling {
        enabled: true,
        glide_ms: 800,
        ..Default::default()
    };
    config.set_device_momentum_scrolling(&key, Some(chosen));
    orch.reload_config(config.clone());
    assert_eq!(published(&orch), chosen.resolve());
    config.set_device_momentum_scrolling(&key, None);
    orch.reload_config(config);
    assert_eq!(published(&orch), None);
}

#[test]
fn protoarc_publishes_its_own_gesture_ring_and_wheel_bindings() {
    use openlogi_core::binding::{GestureDirection, WheelHoldBinding};
    use std::collections::BTreeMap;
    let (mouse, key) = protoarc_fixture();
    let identity = mouse.address.identity.clone();
    let lift = direct_inventory_state(0xb031, Some("fixture-lift"), [0; 4], true);
    let mut config = Config::default();
    let bindings = [
        (
            ButtonId::Back,
            Binding::Gesture(BTreeMap::from([
                (GestureDirection::Click, Action::MouseBack),
                (GestureDirection::Right, Action::Copy),
            ])),
        ),
        (
            ButtonId::MiddleClick,
            Binding::Single(Action::ShowActionsRing),
        ),
        (
            ButtonId::Forward,
            Binding::WheelHold(WheelHoldBinding::horizontal_scroll(Action::Paste)),
        ),
    ];
    for (id, binding) in &bindings {
        config.set_binding(&key, *id, binding.clone());
    }
    config.set_per_app_binding(&key, "editor", ButtonId::Forward, Some(Action::Undo));
    config.set_selected_device(Some("serial:fixture-lift".to_owned()));
    let mut orch = orchestrator(config);
    orch.refresh_inventory(&[lift], &[mouse], false);
    {
        let hooks = orch.shared.hook_maps.read().unwrap();
        let host = &hooks.host_mice[identity.as_str()];
        for (id, binding) in bindings {
            assert_eq!(host.bindings.get(&id), Some(&binding));
        }
    }
    orch.set_current_app(Some(ForegroundApp::unnamed("editor".to_owned())));
    assert_eq!(
        orch.shared.hook_maps.read().unwrap().host_mice[identity.as_str()]
            .bindings
            .get(&ButtonId::Forward),
        Some(&Binding::Single(Action::Undo))
    );
}

#[test]
fn protoarc_ring_snapshots_only_actions_its_physical_mouse_can_run() {
    use openlogi_core::binding::{ActionRingSlot, RingAction};
    let (mouse, key) = protoarc_fixture();
    let lift = direct_inventory_state(0xb031, Some("fixture-lift"), [0; 4], true);
    let mut config = Config::default();
    let layout = &mut config
        .devices
        .entry(key.clone())
        .or_default()
        .action_ring
        .default;
    layout.slots.clear();
    for (slot, action) in [
        (ActionRingSlot::Top, Action::Copy),
        (ActionRingSlot::Left, Action::ToggleSmartShift),
        (
            ActionRingSlot::Right,
            Action::HoldShortcut("Ctrl+X".parse().unwrap()),
        ),
        (ActionRingSlot::Bottom, Action::NextDpiPreset),
    ] {
        layout.set_action(slot, Some(RingAction::new(action).unwrap()));
    }
    config.set_selected_device(Some("serial:fixture-lift".into()));
    let mut orch = orchestrator(config.clone());
    orch.refresh_inventory(&[lift], &[mouse], false);
    let ring = orch.action_ring_session(Some(&key)).unwrap();
    assert_eq!(ring.device_key, key);
    assert_eq!(ring.haptic_route, None);
    assert_eq!(
        ring.layout.slots.keys().copied().collect::<Vec<_>>(),
        [ActionRingSlot::Top]
    );
    config
        .devices
        .get_mut(&key)
        .unwrap()
        .host_pointer
        .calibration = Some(openlogi_core::config::HostCalibration {
        sensor_dpi: 1600.try_into().unwrap(),
        effective_dpi: 800.try_into().unwrap(),
        preset_index: None,
    });
    orch.reload_config(config);
    let ring = orch.action_ring_session(Some(&key)).unwrap();
    assert_eq!(ring.layout.slots.len(), 2);
    assert_eq!(
        ring.layout.slots[&ActionRingSlot::Bottom].action(),
        &Action::NextDpiPreset
    );
}

#[test]
fn protoarc_profiles_follow_the_mouse_across_selection_disable_and_reconnect() {
    let (mut mouse, key) = protoarc_fixture();
    let identity = mouse.address.identity.clone();
    // Force the keyboard ahead of the Lift in canonical inventory order.
    let mut keyboard = direct_inventory_state(0xb020, Some("fixture-keys"), [0; 4], true);
    keyboard.paired[0].kind = DeviceKind::Keyboard;
    keyboard.paired[0].codename = Some("MX Keys Mini".into());
    let lift = direct_inventory_state(0xb031, Some("fixture-lift"), [0; 4], true);
    let inventories = [keyboard, lift];
    let mut config = Config::default();
    config.set_binding("serial:fixture-keys", ButtonId::Back, Action::Redo.into());
    config.set_binding("serial:fixture-lift", ButtonId::Back, Action::Undo.into());
    config.set_binding(&key, ButtonId::Back, Action::Copy.into());
    config.set_binding(&key, ButtonId::Forward, Action::ToggleSmartShift.into());
    config.set_per_app_binding(&key, "editor", ButtonId::Back, Some(Action::Paste));
    let mut orch = orchestrator(config.clone());
    let refresh = |orch: &mut Orchestrator, mouse: &StandaloneDevice| {
        orch.refresh_inventory(&inventories, std::slice::from_ref(mouse), false);
    };
    refresh(&mut orch, &mouse);
    assert_eq!(orch.devices[0].config_key, "serial:fixture-keys");
    for selected in ["serial:fixture-keys", "serial:fixture-lift", &key] {
        config.set_selected_device(Some(selected.to_owned()));
        orch.reload_config(config.clone());
        if selected == "serial:fixture-keys" {
            assert_eq!(orch.current_device().unwrap().config_key, selected);
        }
        let hooks = orch.shared.hook_maps.read().unwrap();
        assert_eq!(
            hooks.selected_device.as_deref(),
            Some("serial:fixture-lift")
        );
        assert_eq!(
            hooks.bindings.get(&ButtonId::Back),
            Some(&Action::Undo.into())
        );
        let host = &hooks.host_mice[identity.as_str()].bindings;
        assert_eq!(host.get(&ButtonId::Back), Some(&Action::Copy.into()));
        assert!(
            !host.contains_key(&ButtonId::Forward),
            "firmware-only assignments cannot fire"
        );
        assert!(
            orch.shared
                .capture_plans
                .borrow()
                .plans()
                .iter()
                .all(|plan| plan.target.route != mouse.route())
        );
    }
    orch.set_current_app(Some(ForegroundApp::unnamed("editor".to_string())));
    let back = |orch: &Orchestrator| {
        orch.shared
            .hook_maps
            .read()
            .unwrap()
            .host_mice
            .get(identity.as_str())
            .and_then(|mouse| mouse.bindings.get(&ButtonId::Back))
            .cloned()
    };
    assert_eq!(back(&orch), Some(Action::Paste.into()));
    config.set_device_enabled(&key, false);
    orch.reload_config(config.clone());
    assert_eq!(back(&orch), None);
    config.set_device_enabled(&key, true);
    orch.reload_config(config);
    mouse.online = false;
    refresh(&mut orch, &mouse);
    assert_eq!(back(&orch), None);
    mouse.online = true;
    refresh(&mut orch, &mouse);
    assert_eq!(back(&orch), Some(Action::Paste.into()));

    orch.refresh_inventory(&[], std::slice::from_ref(&mouse), false);
    assert_eq!(orch.current, 0);
    assert!(orch.current_device().is_none());
    assert!(orch.shared.capture_plans.borrow().plans().is_empty());
    assert!(
        orch.shared
            .hook_maps
            .read()
            .unwrap()
            .selected_device
            .is_none()
    );
    assert_eq!(back(&orch), Some(Action::Paste.into()));
}

#[test]
fn build_devices_keeps_serial_backed_standalone_lights_beside_hidpp_devices() {
    let light_capabilities = openlogi_core::device::LightCapabilities {
        power: true,
        ..openlogi_core::device::LightCapabilities::default()
    };
    let standalone = StandaloneDevice {
        address: RawDeviceAddress {
            vendor_id: 0x046d,
            product_id: 0xc900,
            usage_page: 0xff43,
            usage_id: 0x0202,
            identity: "serial:glow-1".to_string(),
        },
        display_name: "Litra Glow".to_string(),
        manufacturer: Some("Logitech".to_string()),
        serial_number: Some("Glow-1".to_string()),
        unit_id: [0; 4],
        kind: DeviceKind::Light,
        online: true,
        capabilities: None,
        light_capabilities: Some(light_capabilities),
        driver_id: "litra".to_string(),
        registry_model_id: Some("8c900".to_string()),
    };

    let devices = build_devices(
        &Config::default(),
        &[direct_inventory(Some("ABC123"), [0; 4])],
        &[standalone],
    );

    assert_eq!(devices.len(), 2);
    let Some(light) = devices
        .iter()
        .find(|device| device.model_key == "Litra Glow")
    else {
        panic!("standalone light should be retained");
    };
    // Bare identity, route-independent, same as above.
    assert_eq!(light.config_key, "serial:glow-1");
    assert_eq!(light.light_capabilities, Some(light_capabilities));
    assert!(matches!(light.route, Some(DeviceRoute::RawHid { .. })));
}

/// A cabled direct device whose own identity wasn't readable — the shape an
/// offline probe reports, or a device seen for the first time.
fn direct_stable_id() -> DeviceStableId {
    DeviceStableId::Direct {
        vendor_id: 0x046d,
        product_id: 0xc08d,
        identity: DeviceIdentity::Unit([0; 4]),
    }
}

#[test]
fn the_agent_reads_settings_under_the_device_key() {
    // The agent must look under the same key the GUI wrote, or a cabled
    // mouse silently gets no settings applied.
    let mut config = Config::default();
    let mut device = DeviceConfig::default();
    device
        .links
        .insert("direct:046d:c08d".to_string(), LinkConfig::default());
    config.devices.insert("unit:6be9d300".to_string(), device);
    config.set_dpi("unit:6be9d300", Dpi::new(1600));

    let key = config
        .resolve_device_key(&direct_stable_id(), None)
        .expect("resolves through the indexed route");
    assert_eq!(config.devices[key.as_str()].dpi, Some(Dpi::new(1600)));
}

#[test]
fn standalone_selection_never_replaces_the_hidpp_capture_target() {
    let devices = [raw_light_dev("light"), dev("mouse", 1, true)];

    assert_eq!(pick_current(&devices, Some("light")), 1);
    assert_eq!(pick_current(&devices, None), 1);
}

#[test]
fn runtime_selection_falls_back_from_saved_offline_device_to_online_device() {
    let devices = [dev("saved", 1, false), dev("online", 2, true)];

    assert_eq!(pick_current(&devices, Some("saved")), 1);
}

#[test]
fn runtime_selection_keeps_saved_device_when_it_is_online() {
    let devices = [dev("other", 1, true), dev("saved", 2, true)];

    assert_eq!(pick_current(&devices, Some("saved")), 1);
}

#[test]
fn runtime_selection_keeps_saved_device_when_all_devices_are_offline() {
    let devices = [dev("other", 1, false), dev("saved", 2, false)];

    assert_eq!(pick_current(&devices, Some("saved")), 1);
}

#[test]
fn runtime_selection_tracks_online_transition_without_device_set_change() {
    // Both keys are the bare-identity form `resolve_device_key` returns while
    // the device is online (route-independent, per cross-transport identity).
    let saved_key = "unit:01000000";
    let other_key = "unit:02000000";
    let mut config = Config::default();
    config.set_selected_device(Some(saved_key.to_string()));
    let mut orchestrator = orchestrator(config);

    orchestrator.refresh_inventory(
        &[
            direct_inventory_state(0xb023, None, [1, 0, 0, 0], true),
            direct_inventory_state(0xb034, None, [2, 0, 0, 0], false),
        ],
        &[],
        false,
    );
    assert_eq!(orchestrator.current_key(), Some(saved_key));

    orchestrator.refresh_inventory(
        &[
            direct_inventory_state(0xb023, None, [1, 0, 0, 0], false),
            direct_inventory_state(0xb034, None, [2, 0, 0, 0], true),
        ],
        &[],
        false,
    );
    assert_eq!(orchestrator.current_key(), Some(other_key));
}

#[test]
fn a_setting_changed_on_the_device_is_not_replayed_over() {
    use std::collections::BTreeMap;
    // Fn+Esc on the keyboard, or a DPI button, moves the settings revision.
    // The user changed the setting on the device on purpose, so the agent
    // must not write the persisted value back over it.
    let mut inventory = bolt_inventory([0x6b, 0xe9, 0xd3, 0x00]);
    let before = build_devices(&Config::default(), std::slice::from_ref(&inventory), &[]);
    inventory.paired[0].settings_revision += 1;
    let after = build_devices(&Config::default(), &[inventory], &[]);

    let (targets, followup) = plan_reapply(&before, &after, &BTreeMap::new(), None, false);
    assert!(targets.is_empty());
    assert!(followup.is_empty());
}

/// The config that links `keyboard` to `mouse` for host switches.
fn host_switch_link(keyboard: &str, mouse: &str) -> Config {
    let mut config = Config::default();
    config
        .devices
        .entry(keyboard.into())
        .or_default()
        .host_switch_targets = std::iter::once(mouse.into()).collect();
    config
}

/// A mouse that wakes gets its cookie plan on the refresh that sees it
/// online. Here the plan drops a clear held for a pair that is linked again.
/// A plan that read the previous inventory would still see the mouse offline
/// and keep the clear.
#[test]
fn a_waking_mouse_gets_its_cookie_plan_on_the_refresh_that_sees_it() {
    let (keyboard, mouse) = ("unit:01000000", "unit:02000000");
    let byte = openlogi_hid::LeadCookie::for_unit_id([1, 0, 0, 0]).expect("a non-zero byte");
    let mut orchestrator = orchestrator(host_switch_link(keyboard, mouse));
    orchestrator.follower_cookies().requeue(mouse, [byte]);
    let inventory = |mouse_online| {
        [
            direct_inventory_state(0xb023, None, [1, 0, 0, 0], true),
            direct_inventory_state(0xb034, None, [2, 0, 0, 0], mouse_online),
        ]
    };
    orchestrator.refresh_inventory(&inventory(false), &[], false);
    assert_eq!(orchestrator.follower_cookies().held_for(mouse), [byte]);
    orchestrator.refresh_inventory(&inventory(true), &[], false);
    assert!(orchestrator.follower_cookies().held_for(mouse).is_empty());
}

/// A link removed while its keyboard's receiver is unplugged is cleared with
/// the byte that the agent saw while the keyboard was there. The test mouse
/// has no channel, so the planned clear is held again for its next reconnect.
#[test]
fn a_link_removed_after_the_keyboard_left_is_still_cleared() {
    let (keyboard, mouse) = ("unit:01000000", "unit:02000000");
    let byte = openlogi_hid::LeadCookie::for_unit_id([1, 0, 0, 0]).expect("a non-zero byte");
    let mut orchestrator = orchestrator(host_switch_link(keyboard, mouse));
    let mouse_inventory = direct_inventory_state(0xb034, None, [2, 0, 0, 0], true);
    orchestrator.refresh_inventory(
        &[
            direct_inventory_state(0xb023, None, [1, 0, 0, 0], true),
            mouse_inventory.clone(),
        ],
        &[],
        false,
    );
    orchestrator.refresh_inventory(std::slice::from_ref(&mouse_inventory), &[], false);
    orchestrator.reload_config(Config::default());
    assert_eq!(orchestrator.follower_cookies().held_for(mouse), [byte]);
}

#[test]
fn protoarc_shift_and_presets_stay_on_the_physical_source_and_only_presets_persist() {
    use openlogi_core::config::{HostPreset, HostSensorDpi};

    let (mouse, key) = protoarc_fixture();
    let lift_key = "serial:fixture-lift";
    let lift = direct_inventory_state(0xb031, Some("fixture-lift"), [0; 4], true);
    let mut config = Config::default();
    config.set_selected_device(Some(lift_key.into()));
    config.set_dpi_presets(&key, vec![Dpi::new(800), Dpi::new(1600), Dpi::new(3000)]);
    config
        .devices
        .get_mut(&key)
        .unwrap()
        .host_pointer
        .set_sensor_dpi(Some(HostSensorDpi::try_from(1600).unwrap()));
    let mut orch = orchestrator(config.clone());
    orch.refresh_inventory(&[lift], &[mouse], false);
    assert!(
        orch.shared
            .dpi_cycle
            .read()
            .unwrap()
            .host_keys
            .contains(&key)
    );
    assert!(
        !orch
            .shared
            .dpi_cycle
            .read()
            .unwrap()
            .host_keys
            .contains(lift_key)
    );
    let level = |orch: &Orchestrator| {
        orch.effective_host_pointer(&key)
            .calibration
            .unwrap()
            .effective_dpi
            .into_inner()
    };
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(openlogi_core::paths::CONFIG_FILE);
    config.save_to_path(&path).unwrap();
    let (_, file) = openlogi_core::config::ConfigFile::load_from_path(&path).unwrap();
    orch.observable.set_config_revision(file.revision());
    orch.toggle_host_precision(&key);
    assert!(orch.host_precision_latches.contains(&key));
    orch.toggle_host_precision(&key);
    assert!(orch.host_precision_latches.is_empty());
    orch.toggle_host_precision(&key);
    orch.hold_host_dpi_shift(&key, true);
    assert_eq!(level(&orch), 800);
    assert!(
        super::super::host_sensitivity::save_preset(&path, lift_key, HostPreset::Next)
            .unwrap()
            .is_none()
    );
    let saved = super::super::host_sensitivity::save_preset(&path, &key, HostPreset::Next)
        .unwrap()
        .unwrap();
    let (latest, file) = openlogi_core::config::ConfigFile::load_from_path(&path).unwrap();
    saved.publish(&mut orch, latest, file.revision());
    assert_eq!(level(&orch), 800);
    assert!(orch.host_precision_latches.is_empty());
    orch.hold_host_dpi_shift(&key, false);
    assert_eq!(level(&orch), 3000);
    let saved = Config::load_from_path(&path).unwrap();
    assert_eq!(
        saved.devices[&key]
            .host_pointer
            .calibration
            .unwrap()
            .effective_dpi
            .into_inner(),
        3000
    );
    assert_eq!(saved.selected_device(), Some(lift_key));

    // Re-selecting the same preset exits precision without rewriting the file.
    orch.toggle_host_precision(&key);
    let selection = super::super::host_sensitivity::save_preset(&path, &key, HostPreset::Index(2))
        .unwrap()
        .unwrap();
    let (latest, unchanged) = openlogi_core::config::ConfigFile::load_from_path(&path).unwrap();
    assert_eq!(unchanged.revision(), file.revision());
    selection.publish(&mut orch, latest, unchanged.revision());
    assert!(orch.host_precision_latches.is_empty());

    // A second writer can edit the Lift between saving and publishing. The
    // GUI and the agent must both adopt that newer revision.
    let selection = super::super::host_sensitivity::save_preset(&path, &key, HostPreset::Index(0))
        .unwrap()
        .unwrap();
    let mut other = openlogi_core::config::ConfigEdit::load(&path).unwrap();
    other.config_mut().set_device_enabled(lift_key, false);
    other.commit().unwrap();
    let (latest, newest) = openlogi_core::config::ConfigFile::load_from_path(&path).unwrap();
    selection.publish(&mut orch, latest, newest.revision());
    assert!(!orch.config.device_enabled(lift_key));
    assert_eq!(level(&orch), 800);
    assert_eq!(
        orch.observable.read(|snapshot| snapshot.config_revision),
        newest.revision()
    );
}
