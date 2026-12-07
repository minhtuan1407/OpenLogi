use gpui::{Modifiers, TestAppContext, px, size};
use gpui_kit::component::slider::SliderEvent;
use openlogi_core::config::Config;

use super::*;
use crate::services::assets::AssetResolver;
use crate::state::{
    DeviceRecord, Sources,
    tests::{direct_inventory, protoarc_mouse},
};

fn select_protoarc(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    cx.update(|cx| {
        let resolver = AssetResolver::new();
        let (commands, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let state =
            cx.new(|_| AppState::new(Sources::in_memory(Config::ephemeral(), &resolver, commands)));
        AppState::set_global(state, cx);
        AppState::apply(cx, |state| {
            state.refresh_inventories(
                &[direct_inventory([1, 2, 3, 4])],
                &[protoarc_mouse()],
                &resolver,
                &[],
            )
        });
        AppState::apply(cx, |state| {
            state.select_device(
                state
                    .devices()
                    .iter()
                    .position(DeviceRecord::is_host_mouse)
                    .unwrap(),
            )
        });
    });
}

#[gpui::test]
fn protoarc_pointer_controls_save_to_the_mouse_that_opened_them(cx: &mut TestAppContext) {
    select_protoarc(cx);
    let (view, cx) = cx.add_window_view(|_, cx| HostPointerPanel::new(cx));
    cx.simulate_resize(size(px(1100.), px(800.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let slider = view.read_with(cx, |view, _| {
        view.sliders.as_ref().unwrap().pointer.slider().clone()
    });
    slider.update(cx, |_, cx| cx.emit(SliderEvent::Release(150.0.into())));
    cx.run_until_parked();
    for (selector, fraction) in [
        ("host-precision-hold-control", 5.0 / 6.0),
        ("host-horizontal-hold-control", 0.90),
        ("host-reverse-scroll-control", 0.5),
    ] {
        let bounds = cx.debug_bounds(selector).expect(selector);
        let mut at = bounds.center();
        at.x = bounds.origin.x + bounds.size.width * fraction;
        cx.simulate_click(at, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    cx.update(|_, cx| {
        let state = AppState::try_read(cx).unwrap();
        let (key, before) = state.current_host_pointer().unwrap();
        assert_eq!(before.pointer_speed.percent(), 150);
        assert_eq!(before.precision_button, Some(HostThumbButton::Forward));
        assert_eq!(before.horizontal_button, None);
        assert!(
            state
                .wheel_hold_buttons()
                .contains(&openlogi_core::binding::ButtonId::Back)
        );
        assert!(
            state
                .wheel_hold_buttons()
                .contains(&openlogi_core::binding::ButtonId::Forward)
        );
        assert!(before.reverse_scroll);

        AppState::apply(cx, |state| {
            state.commit_wheel_hold(openlogi_core::binding::ButtonId::Back, false)
        });
        let holds = AppState::try_read(cx).unwrap().wheel_hold_buttons();
        assert!(!holds.contains(&openlogi_core::binding::ButtonId::Back));
        assert!(holds.contains(&openlogi_core::binding::ButtonId::Forward));
        AppState::apply(cx, |state| state.commit_host_wheel_holds(&key, [false; 2]));
        assert!(
            AppState::try_read(cx)
                .unwrap()
                .wheel_hold_buttons()
                .is_empty()
        );

        AppState::apply(cx, |state| {
            let other = state
                .devices()
                .iter()
                .position(|record| !record.is_host_mouse())
                .unwrap();
            state.select_device(other)
        });
        assert!(
            AppState::try_read(cx)
                .unwrap()
                .current_host_pointer()
                .is_none()
        );
        AppState::apply(cx, |state| {
            state.commit_host_pointer(&key, |settings| settings.reverse_scroll = false)
        });
        AppState::apply(cx, |state| {
            state.select_device(
                state
                    .devices()
                    .iter()
                    .position(DeviceRecord::is_host_mouse)
                    .unwrap(),
            )
        });
        assert_eq!(
            AppState::try_read(cx).unwrap().current_host_pointer(),
            Some((key, before))
        );
    });
}

#[gpui::test]
fn protoarc_calibration_and_presets_use_only_the_open_mouse(cx: &mut TestAppContext) {
    use openlogi_core::config::{HostEffectiveDpi, HostSensorDpi};
    select_protoarc(cx);
    let (view, cx) = cx.add_window_view(|_, cx| HostPointerPanel::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let bounds = cx
        .debug_bounds("host-sensor-dpi-control")
        .expect("physical DPI selector");
    let mut at = bounds.center();
    at.x = bounds.origin.x + bounds.size.width * 0.625;
    cx.simulate_click(at, Modifiers::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let slider = view.read_with(cx, |view, _| {
        view.sliders.as_ref().unwrap().effective.slider().clone()
    });
    slider.update(cx, |_, cx| cx.emit(SliderEvent::Release(2400.0.into())));
    cx.run_until_parked();
    cx.update(|_, cx| {
        let state = AppState::try_read(cx).unwrap();
        let (key, settings) = state.current_host_pointer().unwrap();
        let calibration = settings.calibration.unwrap();
        assert_eq!(
            calibration.sensor_dpi,
            HostSensorDpi::try_from(1600).unwrap()
        );
        let high = HostEffectiveDpi::try_from(2400).unwrap();
        assert_eq!(calibration.effective_dpi, high);
        AppState::apply(cx, |state| state.edit_host_presets(&key, high, None));
        AppState::apply(cx, |state| state.edit_host_presets(&key, high, None));
        assert_eq!(AppState::try_read(cx).unwrap().dpi_presets().len(), 2);
        AppState::apply(cx, |state| state.set_host_dpi(&key, high, Some(1)));
        AppState::apply(cx, |state| state.edit_host_presets(&key, high, Some(0)));
        let selected = AppState::try_read(cx)
            .unwrap()
            .current_host_pointer()
            .unwrap()
            .1;
        assert_eq!(selected.calibration.unwrap().preset_index, Some(0));
        assert_eq!(AppState::try_read(cx).unwrap().dpi_presets().len(), 1);
        AppState::apply(cx, |state| {
            state.select_device(
                state
                    .devices()
                    .iter()
                    .position(|record| !record.is_host_mouse())
                    .unwrap(),
            )
        });
        AppState::apply(cx, |state| state.edit_host_presets(&key, high, None));
        assert!(AppState::try_read(cx).unwrap().dpi_presets().is_empty());
    });
}

#[gpui::test]
fn protoarc_conflicting_pointer_choices_preserve_the_new_action_and_other_thumb(
    cx: &mut TestAppContext,
) {
    use openlogi_core::binding::{Action, ButtonId};
    select_protoarc(cx);
    cx.update(|cx| {
        let (key, _) = AppState::try_read(cx)
            .unwrap()
            .current_host_pointer()
            .unwrap();
        AppState::apply(cx, |state| {
            state.commit_host_wheel_holds(&key, [true, true])
        });
        AppState::apply(cx, |state| {
            state.commit_host_pointer(&key, |settings| {
                settings.precision_button = Some(HostThumbButton::Back);
            })
        });
        AppState::apply(cx, |state| {
            state.commit_binding(ButtonId::Back, Action::ShowActionsRing)
        });
        let state = AppState::try_read(cx).unwrap();
        assert!(state.host_hold_blocked(ButtonId::Back));
        assert!(!state.host_hold_blocked(ButtonId::Forward));
        assert_eq!(
            state.current_host_pointer().unwrap().1.precision_button,
            None
        );
        assert!(!state.wheel_hold_buttons().contains(&ButtonId::Back));
        assert!(state.wheel_hold_buttons().contains(&ButtonId::Forward));
    });
    let (_, cx) = cx.add_window_view(|_, cx| HostPointerPanel::new(cx));
    cx.simulate_resize(size(px(1100.), px(900.)));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    for (row, fraction) in [
        ("host-horizontal-hold-control", 3.0 / 8.0),
        ("host-horizontal-hold-control", 7.0 / 8.0),
        ("host-precision-hold-control", 0.5),
    ] {
        let bounds = cx.debug_bounds(row).unwrap();
        let mut position = bounds.center();
        position.x = bounds.origin.x + bounds.size.width * fraction;
        cx.simulate_click(position, Modifiers::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }
    cx.update(|_, cx| {
        let state = AppState::try_read(cx).unwrap();
        assert_eq!(
            state.button_bindings().get(&ButtonId::Back),
            Some(&Action::ShowActionsRing)
        );
        assert!(!state.wheel_hold_buttons().contains(&ButtonId::Back));
        assert!(state.wheel_hold_buttons().contains(&ButtonId::Forward));
        assert_eq!(
            state.current_host_pointer().unwrap().1.precision_button,
            None
        );
    });
}
