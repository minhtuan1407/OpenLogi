use gpui::{AppContext as _, Modifiers, TestAppContext, px, size};
use gpui_kit::component::slider::SliderEvent;
use openlogi_core::config::Config;

use super::*;
use crate::services::assets::AssetResolver;
use crate::state::{
    DeviceRecord, Sources,
    tests::{direct_inventory, protoarc_mouse},
};

#[gpui::test]
fn protoarc_pointer_controls_save_to_the_mouse_that_opened_them(cx: &mut TestAppContext) {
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
        ("host-horizontal-hold-control", 0.5),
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
        assert_eq!(before.horizontal_button, Some(HostThumbButton::Back));
        assert!(before.reverse_scroll);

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
