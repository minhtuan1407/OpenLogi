use gpui::{
    AppContext as _, Context, IntoElement, Modifiers, ParentElement as _, Render, Styled as _,
    TestAppContext, VisualTestContext, Window, div, px, size,
};
use openlogi_core::config::{Config, HostChannel};

use super::host_channels_card;
use crate::services::assets::AssetResolver;
use crate::state::{
    AppState, DeviceKey, DeviceRecord, Sources, StateEvent,
    tests::{direct_inventory, protoarc_mouse},
};
use crate::ui::theme;

struct ChannelCard {
    _changes: gpui::Subscription,
}

impl Render for ChannelCard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .children(host_channels_card(theme::palette(cx), cx))
    }
}

fn redraw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(bounds.center(), Modifiers::none());
    redraw(cx);
}

fn select(cx: &mut VisualTestContext, key: &DeviceKey) {
    cx.update(|_, cx| {
        AppState::apply(cx, |state| {
            let index = state
                .devices()
                .iter()
                .position(|record| &record.device_key() == key)
                .unwrap();
            state.select_device(index)
        });
    });
    redraw(cx);
}

fn bluetooth_label(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| {
        let (_, labels) = AppState::try_read(cx)
            .unwrap()
            .current_host_channel_labels()
            .unwrap();
        labels.label(HostChannel::Bluetooth1).map(str::to_owned)
    })
}

#[gpui::test]
fn host_channel_dialog_saves_clears_and_cannot_retarget_another_mouse(cx: &mut TestAppContext) {
    let (first, second, logitech) = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        let (commands, _receiver) = tokio::sync::mpsc::unbounded_channel();
        let resolver = AssetResolver::new();
        let state =
            cx.new(|_| AppState::new(Sources::in_memory(Config::ephemeral(), &resolver, commands)));
        AppState::set_global(state, cx);
        let first = protoarc_mouse();
        let mut second = first.clone();
        second.address.identity = "stable:second-test-mouse".into();
        AppState::apply(cx, |state| {
            state.refresh_inventories(
                &[direct_inventory([1, 2, 3, 4])],
                &[first, second],
                &resolver,
                &[],
            )
        });
        let state = AppState::try_read(cx).unwrap();
        let mut mice = state
            .devices()
            .iter()
            .filter(|record| record.is_host_mouse())
            .map(DeviceRecord::device_key);
        let other = state
            .devices()
            .iter()
            .find(|record| !record.is_host_mouse())
            .unwrap();
        (
            mice.next().unwrap(),
            mice.next().unwrap(),
            other.device_key(),
        )
    });
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| ChannelCard {
            _changes: AppState::repaint_on(cx, |event| {
                matches!(event, StateEvent::DeviceConfigChanged(_))
            }),
        });
        gpui_kit::component::Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(800.), px(600.)));
    select(cx, &first);
    for row in [
        "host-channel-0-edit",
        "host-channel-1-edit",
        "host-channel-2-edit",
    ] {
        assert!(cx.debug_bounds(row).is_some(), "{row} offers an editor");
    }
    press(cx, "host-channel-1-edit");
    cx.simulate_input("Desk");
    press(cx, "dialog-save");
    assert_eq!(bluetooth_label(cx).as_deref(), Some("Desk"));

    press(cx, "host-channel-1-edit");
    cx.simulate_input("ignored");
    press(cx, "dialog-cancel");
    assert_eq!(bluetooth_label(cx).as_deref(), Some("Desk"));
    press(cx, "host-channel-1-edit");
    cx.simulate_input("stale");
    select(cx, &second);
    press(cx, "dialog-save");
    assert_eq!(bluetooth_label(cx), None);
    select(cx, &first);
    assert_eq!(bluetooth_label(cx).as_deref(), Some("Desk"));

    press(cx, "host-channel-1-edit");
    cx.simulate_keystrokes("end backspace backspace backspace backspace");
    press(cx, "dialog-save");
    assert_eq!(bluetooth_label(cx), None);
    select(cx, &logitech);
    assert!(cx.debug_bounds("host-channel-0-edit").is_none());
}
