//! Pointer and wheel controls for a mouse managed by the Linux input driver.

mod sensitivity;

use std::ops::RangeInclusive;

use gpui::{
    App, AppContext as _, Context, Entity, IntoElement, ParentElement, Render, SharedString,
    Styled, Subscription, Window, div,
};
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _,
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
    momentum: Entity<super::momentum::MomentumPanel>,
    key: DeviceKey,
    pointer: CommitSlider<u16>,
    effective: CommitSlider<u16>,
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
                    StateEvent::SettingsChanged
                        | StateEvent::DeviceConfigChanged(_)
                        | StateEvent::DpiChanged(_)
                        | StateEvent::BindingsChanged(_)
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
            effective: sensitivity::effective_slider(key.clone(), settings, cx),
            momentum: cx.new(|cx| {
                super::momentum::MomentumPanel::new(
                    super::momentum::MomentumScope::Host(key.clone()),
                    cx,
                )
            }),
            pointer: make(
                HostSpeed::RANGE,
                settings.pointer_speed.percent(),
                |settings, value| {
                    if settings.calibration.is_none()
                        && let Ok(speed) = HostSpeed::try_from(value)
                    {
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

fn available_thumbs(cx: &App) -> [bool; 2] {
    [HostThumbButton::Back, HostThumbButton::Forward].map(|thumb| {
        AppState::try_read(cx).is_none_or(|state| !state.host_hold_blocked(thumb.button_id()))
    })
}

fn hold_help(help: SharedString, available: [bool; 2]) -> SharedString {
    if available.contains(&false) {
        format!("{help} {}", tr!("pointer.host_hold_conflict")).into()
    } else {
        help
    }
}

fn button_choice(
    id: &'static str,
    selected: Option<HostThumbButton>,
    key: DeviceKey,
    available: [bool; 2],
    change: fn(&mut HostPointerSettings, Option<HostThumbButton>),
    cx: &App,
) -> impl IntoElement {
    choice_segments(
        id,
        [
            (None, tr!("common.off")),
            (Some(HostThumbButton::Back), tr!("actions.back")),
            (Some(HostThumbButton::Forward), tr!("actions.forward")),
        ],
        selected,
        [true, available[0], available[1]],
        move |choice, cx| {
            AppState::apply(cx, |state| {
                state.commit_host_pointer(&key, |settings| change(settings, choice))
            });
        },
        cx,
    )
}

fn choice_segments<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    choices: [(T, SharedString); N],
    selected: T,
    enabled: [bool; N],
    on_pick: impl Fn(T, &mut App) + 'static,
    cx: &App,
) -> impl IntoElement {
    let values = choices.each_ref().map(|(value, _)| *value);
    ButtonGroup::new(id)
        .w_full()
        .outline()
        .children(
            choices
                .into_iter()
                .enumerate()
                .map(|(index, (value, label))| {
                    Button::new((id, index))
                        .flex_1()
                        .label(label)
                        .disabled(!enabled[index])
                        .selected(value == selected)
                        .selected_segment(value == selected, cx)
                }),
        )
        .on_click(move |indices, _, cx| {
            if let Some(&index) = indices.first()
                && enabled.get(index) == Some(&true)
            {
                on_pick(values[index], cx);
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
        let available = available_thumbs(cx);
        let pointer = v_flex()
            .gap_4()
            .child(sensitivity::sensor_row(self.key.clone(), settings, cx))
            .child(if let Some(calibration) = settings.calibration {
                sensitivity::controls(&self.key, &self.effective, calibration, window, cx)
                    .into_any_element()
            } else {
                speed_row(
                    tr!("pointer.pointer_speed"),
                    &self.pointer,
                    settings.pointer_speed.percent(),
                    window,
                    cx,
                )
                .into_any_element()
            })
            .child(stacked_row(
                "host-precision-hold",
                pal,
                tr!("pointer.host_precision_button"),
                hold_help(tr!("pointer.host_precision_help"), available),
                button_choice(
                    "host-precision-choice",
                    settings.precision_button,
                    self.key.clone(),
                    available,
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
        let wheel_key = self.key.clone();
        let available = available_thumbs(cx);
        let held = [
            openlogi_core::binding::ButtonId::Back,
            openlogi_core::binding::ButtonId::Forward,
        ]
        .map(|button| {
            AppState::try_read(cx).is_some_and(|state| state.wheel_hold_buttons().contains(&button))
        });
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
                hold_help(tr!("pointer.host_horizontal_help"), available),
                choice_segments(
                    "host-horizontal-choice",
                    [
                        ([false, false], tr!("common.off")),
                        ([true, false], tr!("actions.back")),
                        ([false, true], tr!("actions.forward")),
                        ([true, true], tr!("pointer.host_both_buttons")),
                    ],
                    held,
                    [true, available[0], available[1], available == [true, true]],
                    move |choice, cx| {
                        AppState::apply(cx, |state| {
                            state.commit_host_wheel_holds(&wheel_key, choice)
                        });
                    },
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
            .child(div().w_full().child(PanelCard::new(
                tr!("pointer.momentum_title"),
                Icon::empty().path("action-icons/mouse.svg"),
                sliders.momentum.clone().into_any_element(),
            )))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests;
