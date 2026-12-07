//! Labels for the three positions on the ProtoArc's physical channel switch.

use gpui::{
    AnyElement, App, AppContext as _, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, Styled as _, Window, div, px,
};
use gpui_kit::component::{
    Icon, IconName, WindowExt as _, button::Button, h_flex, input::InputState, v_flex,
};
use openlogi_core::config::HostChannel;

use crate::state::{AppState, DeviceKey};
use crate::ui::components::{PanelCard, control_input, save_cancel_footer};
use crate::ui::theme::{self, Palette, Typography as _};

#[cfg(test)]
mod tests;

pub(super) fn host_channels_card(pal: Palette, cx: &App) -> Option<AnyElement> {
    let (key, labels) = AppState::try_read(cx)?.current_host_channel_labels()?;
    let body = v_flex()
        .gap_4()
        .child(
            div()
                .text_caption()
                .text_color(pal.text_muted)
                .child(tr!("device.host_channels_help")),
        )
        .children(
            HostChannel::ALL
                .into_iter()
                .enumerate()
                .map(|(index, channel)| {
                    channel_row(&key, channel, index, labels.label(channel), pal)
                }),
        );
    Some(
        PanelCard::new(
            tr!("device.host_channels"),
            Icon::new(IconName::Network),
            body,
        )
        .into_any_element(),
    )
}

fn channel_title(channel: HostChannel) -> SharedString {
    match channel {
        HostChannel::Receiver => tr!("device.host_channel_receiver"),
        HostChannel::Bluetooth1 => tr!("device.host_channel_bluetooth", number => 1),
        HostChannel::Bluetooth2 => tr!("device.host_channel_bluetooth", number => 2),
    }
}

fn channel_row(
    key: &DeviceKey,
    channel: HostChannel,
    index: usize,
    label: Option<&str>,
    pal: Palette,
) -> impl IntoElement {
    let key = key.clone();
    let label = label.map(str::to_owned);
    h_flex()
        .id(("host-channel", index))
        .w_full()
        .min_w_0()
        .gap_3()
        .items_center()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    div()
                        .text_body()
                        .text_color(pal.text_primary)
                        .child(channel_title(channel)),
                )
                .children(label.as_ref().map(|name| {
                    div()
                        .text_caption()
                        .text_color(pal.text_muted)
                        .child(name.clone())
                })),
        )
        .child(
            div()
                .flex_none()
                .debug_selector(move || format!("host-channel-{index}-edit"))
                .child(
                    Button::new(("host-channel-edit", index))
                        .compact()
                        .label(tr!("common.edit"))
                        .on_click(move |_, window, cx| {
                            open_label_dialog(
                                window,
                                cx,
                                key.clone(),
                                channel,
                                label.as_deref().unwrap_or_default(),
                            );
                        }),
                ),
        )
}

fn open_label_dialog(
    window: &mut Window,
    cx: &mut App,
    key: DeviceKey,
    channel: HostChannel,
    label: &str,
) {
    let input = cx.new(|cx| {
        let mut input = InputState::new(window, cx);
        input.set_value(label.to_owned(), window, cx);
        input
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        input.update(cx, |input, cx| input.focus(window, cx));
        dialog
            .w(px(420.))
            .title(tr!("device.host_channel_label", channel => channel_title(channel)))
            .child(
                v_flex().gap_2().child(control_input(&input)).child(
                    div()
                        .text_caption()
                        .text_color(theme::palette(cx).text_muted)
                        .child(tr!("device.host_channel_label_help")),
                ),
            )
            .footer(save_cancel_footer())
            .on_ok({
                let input = input.clone();
                let key = key.clone();
                move |_, _, cx| {
                    let label = input.read(cx).value();
                    AppState::apply(cx, |state| {
                        state.commit_host_channel_label(&key, channel, &label)
                    });
                    true
                }
            })
    });
}
