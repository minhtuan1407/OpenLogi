//! Pointer and wheel controls for a mouse managed by the Linux input driver.

use std::ops::RangeInclusive;

use gpui::{
    App, Context, IntoElement, ParentElement, Render, SharedString, Styled, Subscription, Window,
    div,
};
use gpui_kit::component::{
    Icon, Selectable as _,
    button::{Button, ButtonGroup},
    h_flex,
    slider::Slider,
    v_flex,
};
use openlogi_core::config::{HostPointerSettings, HostSpeed, HostThumbButton, PrecisionSpeed};

use crate::state::{AppState, DeviceKey, StateEvent};
use crate::ui::commit_slider::{CommitSlider, SliderRange};
use crate::ui::components::{PanelCard, Toggle, stacked_row, toggle_row};
use crate::ui::slider_row::SliderRow;
use crate::ui::theme::{self, SelectableStyle as _};

/// Sliders belong to the mouse for which a drag started.
struct MouseSliders {
    key: DeviceKey,
    pointer: CommitSlider<u16>,
    precision: CommitSlider<u16>,
    wheel: CommitSlider<u16>,
}

/// The host-managed mouse's Pointer tab.
pub(crate) struct HostPointerPanel {
    sliders: Option<MouseSliders>,
    _state_changes: Subscription,
}

impl HostPointerPanel {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            sliders: None,
            _state_changes: AppState::repaint_on(cx, |event| {
                matches!(
                    event,
                    StateEvent::SettingsChanged | StateEvent::DeviceConfigChanged(_)
                )
            }),
        }
    }
}

impl MouseSliders {
    fn new(
        key: DeviceKey,
        settings: HostPointerSettings,
        cx: &mut Context<HostPointerPanel>,
    ) -> Self {
        let make = |range: RangeInclusive<u16>,
                    initial,
                    change: fn(&mut HostPointerSettings, u16),
                    cx: &mut Context<HostPointerPanel>| {
            let key = key.clone();
            CommitSlider::new(
                SliderRange::new(*range.start(), *range.end()).step(5.),
                initial,
                cx,
                move |_, value, cx| {
                    AppState::apply(cx, |state| {
                        state.commit_host_pointer(&key, |settings| change(settings, value))
                    });
                },
            )
        };
        Self {
            pointer: make(
                HostSpeed::RANGE,
                settings.pointer_speed.percent(),
                |settings, value| {
                    if let Ok(speed) = HostSpeed::try_from(value) {
                        settings.pointer_speed = speed;
                    }
                },
                cx,
            ),
            precision: make(
                PrecisionSpeed::RANGE,
                settings.precision_speed.percent(),
                |settings, value| {
                    if let Ok(speed) = PrecisionSpeed::try_from(value) {
                        settings.precision_speed = speed;
                    }
                },
                cx,
            ),
            wheel: make(
                HostSpeed::RANGE,
                settings.scroll_speed.percent(),
                |settings, value| {
                    if let Ok(speed) = HostSpeed::try_from(value) {
                        settings.scroll_speed = speed;
                    }
                },
                cx,
            ),
            key,
        }
    }
}

fn speed_row(
    label: SharedString,
    slider: &CommitSlider<u16>,
    stored: u16,
    window: &mut Window,
    cx: &mut App,
) -> SliderRow {
    slider.sync(stored, window, cx);
    let percent = |value| tr!("pointer.pointer_speed_percent", percent => value);
    SliderRow::new(label, Slider::new(slider.slider()).horizontal())
        .value(percent(slider.shown(stored)), [percent(300)])
}

fn button_choice(
    id: &'static str,
    selected: Option<HostThumbButton>,
    key: DeviceKey,
    change: fn(&mut HostPointerSettings, Option<HostThumbButton>),
    cx: &App,
) -> impl IntoElement {
    let choices = [
        None,
        Some(HostThumbButton::Back),
        Some(HostThumbButton::Forward),
    ];
    ButtonGroup::new(id)
        .w_full()
        .outline()
        .children(
            choices
                .into_iter()
                .zip([
                    tr!("common.off"),
                    tr!("actions.back"),
                    tr!("actions.forward"),
                ])
                .enumerate()
                .map(|(index, (choice, label))| {
                    Button::new((id, index))
                        .flex_1()
                        .label(label)
                        .selected(selected == choice)
                        .selected_segment(selected == choice, cx)
                }),
        )
        .on_click(move |indices, _, cx| {
            if let Some(&choice) = indices.first().and_then(|index| choices.get(*index)) {
                AppState::apply(cx, |state| {
                    state.commit_host_pointer(&key, |settings| change(settings, choice))
                });
            }
        })
}

impl MouseSliders {
    fn pointer_card(
        &self,
        settings: HostPointerSettings,
        window: &mut Window,
        cx: &mut App,
    ) -> PanelCard {
        let pal = theme::palette(cx);
        let pointer = v_flex()
            .gap_4()
            .child(speed_row(
                tr!("pointer.pointer_speed"),
                &self.pointer,
                settings.pointer_speed.percent(),
                window,
                cx,
            ))
            .child(stacked_row(
                "host-precision-hold",
                pal,
                tr!("pointer.host_precision_button"),
                tr!("pointer.host_precision_help"),
                button_choice(
                    "host-precision-choice",
                    settings.precision_button,
                    self.key.clone(),
                    |settings, choice| settings.precision_button = choice,
                    cx,
                ),
            ))
            .child(
                speed_row(
                    tr!("pointer.host_precision_speed"),
                    &self.precision,
                    settings.precision_speed.percent(),
                    window,
                    cx,
                )
                .description(tr!("pointer.host_precision_relative")),
            );
        PanelCard::new(
            tr!("device.pointer_tuning"),
            Icon::empty().path("action-icons/gauge.svg"),
            pointer,
        )
        .fill()
    }

    fn scrolling_card(
        &self,
        settings: HostPointerSettings,
        window: &mut Window,
        cx: &mut App,
    ) -> PanelCard {
        let pal = theme::palette(cx);
        let reverse_key = self.key.clone();
        let scrolling = v_flex()
            .gap_4()
            .child(speed_row(
                tr!("pointer.host_scroll_speed"),
                &self.wheel,
                settings.scroll_speed.percent(),
                window,
                cx,
            ))
            .child(toggle_row(
                "host-reverse-scroll",
                pal,
                tr!("pointer.invert_scroll_direction"),
                tr!("pointer.scroll_direction_description"),
                Toggle::new("host-reverse-wheel")
                    .selected(settings.reverse_scroll)
                    .on_change(move |reverse, _, cx| {
                        AppState::apply(cx, |state| {
                            state.commit_host_pointer(&reverse_key, |settings| {
                                settings.reverse_scroll = *reverse;
                            })
                        });
                    }),
            ))
            .child(stacked_row(
                "host-horizontal-hold",
                pal,
                tr!("pointer.host_horizontal_button"),
                tr!("pointer.host_horizontal_help"),
                button_choice(
                    "host-horizontal-choice",
                    settings.horizontal_button,
                    self.key.clone(),
                    |settings, choice| settings.horizontal_button = choice,
                    cx,
                ),
            ));
        PanelCard::new(
            tr!("pointer.scrolling"),
            Icon::empty().path("action-icons/mouse.svg"),
            scrolling,
        )
        .fill()
    }
}

impl Render for HostPointerPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((key, settings)) = AppState::try_read(cx).and_then(AppState::current_host_pointer)
        else {
            self.sliders = None;
            return div().into_any_element();
        };
        if self
            .sliders
            .as_ref()
            .is_some_and(|sliders| sliders.key != key)
        {
            self.sliders = None;
        }
        let sliders = self
            .sliders
            .get_or_insert_with(|| MouseSliders::new(key, settings, cx));
        h_flex()
            .w_full()
            .items_stretch()
            .gap_4()
            .flex_wrap()
            .child(super::pointer_grid_card(
                sliders.pointer_card(settings, window, cx),
            ))
            .child(super::pointer_grid_card(
                sliders.scrolling_card(settings, window, cx),
            ))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
