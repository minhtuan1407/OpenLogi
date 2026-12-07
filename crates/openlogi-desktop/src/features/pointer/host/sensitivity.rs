//! Software sensitivity and presets for a mouse with a physical DPI selector.

use gpui::{App, Context, IntoElement, ParentElement, Styled, Window, div, px};
use gpui_kit::component::{
    IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    slider::Slider,
    v_flex,
};
use openlogi_core::config::{
    HostCalibration, HostEffectiveDpi, HostPointerSettings, HostSensorDpi, host_dpi_presets,
};

use super::HostPointerPanel;
use crate::state::{AppState, DeviceKey};
use crate::ui::commit_slider::{CommitSlider, SliderRange};
use crate::ui::components::{PresetChip, stacked_row};
use crate::ui::slider_row::SliderRow;
use crate::ui::theme::{self, SelectableStyle as _, Typography as _};

pub(super) fn sensor_row(
    key: DeviceKey,
    settings: HostPointerSettings,
    cx: &App,
) -> impl IntoElement {
    let selected = settings.calibration.map(|c| c.sensor_dpi);
    let choices = [None, Some(1000), Some(1600), Some(2400)]
        .map(|value| value.and_then(|dpi| HostSensorDpi::try_from(dpi).ok()));
    let group = ButtonGroup::new("host-sensor-levels")
        .outline()
        .children(choices.into_iter().enumerate().map(|(index, choice)| {
            Button::new(("host-sensor-level", index))
                .flex_1()
                .label(choice.map_or_else(|| tr!("common.off"), |dpi| dpi.to_string().into()))
                .selected(choice == selected)
                .selected_segment(choice == selected, cx)
        }))
        .on_click(move |indices, _, cx| {
            if let Some(choice) = indices.first().and_then(|index| choices.get(*index)) {
                AppState::apply(cx, |state| {
                    state.commit_host_pointer(&key, |settings| settings.set_sensor_dpi(*choice))
                });
            }
        });
    stacked_row(
        "host-sensor-dpi",
        theme::palette(cx),
        tr!("pointer.host_sensor_dpi"),
        tr!("pointer.host_sensor_dpi_help"),
        group,
    )
}

pub(super) fn effective_slider(
    key: DeviceKey,
    settings: HostPointerSettings,
    cx: &mut Context<HostPointerPanel>,
) -> CommitSlider<u16> {
    let range = HostEffectiveDpi::RANGE;
    let initial = settings
        .calibration
        .map_or_else(|| *range.start(), |cal| cal.effective_dpi.into_inner());
    CommitSlider::new(
        SliderRange::new(*range.start(), *range.end()).step(100.),
        initial,
        cx,
        move |_, value, cx| {
            if let Ok(target) = HostEffectiveDpi::try_from(value) {
                AppState::apply(cx, |state| state.set_host_dpi(&key, target, None));
            }
        },
    )
}

pub(super) fn controls(
    key: &DeviceKey,
    slider: &CommitSlider<u16>,
    calibration: HostCalibration,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    let pal = theme::palette(cx);
    let current = calibration.effective_dpi;
    slider.sync(current.into_inner(), window, cx);
    let presets = AppState::try_read(cx)
        .map_or_else(Vec::new, |state| host_dpi_presets(&state.dpi_presets()));
    let chosen = calibration
        .preset_index
        .filter(|&index| presets.get(index) == Some(&current));
    let add_key = key.clone();
    let add = Button::new("host-dpi-preset-add")
        .compact()
        .outline()
        .h(px(28.))
        .icon(IconName::Plus)
        .label(tr!("common.add"))
        .on_click(move |_, _, cx| {
            AppState::apply(cx, |state| state.edit_host_presets(&add_key, current, None));
        });
    v_flex()
        .gap_3()
        .w_full()
        .child(
            SliderRow::new(
                tr!("pointer.host_effective_dpi"),
                Slider::new(slider.slider()).horizontal(),
            )
            .value(
                slider.shown(current.into_inner()).to_string(),
                [HostEffectiveDpi::RANGE.end().to_string()],
            )
            .description(tr!("pointer.host_effective_dpi_help")),
        )
        .child(
            v_flex()
                .gap_2()
                .child(
                    div()
                        .text_caption()
                        .text_color(pal.text_muted)
                        .child(tr!("common.presets")),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .children(presets.into_iter().enumerate().map(|(index, level)| {
                            preset_chip(
                                key,
                                index,
                                level,
                                level == current && chosen.is_none_or(|chosen| chosen == index),
                            )
                        }))
                        .child(add),
                ),
        )
}

fn preset_chip(
    key: &DeviceKey,
    index: usize,
    level: HostEffectiveDpi,
    selected: bool,
) -> impl IntoElement {
    let apply_key = key.clone();
    let remove_key = key.clone();
    let remove = tr!("common.remove_named_item", name => format!("{level} DPI"));
    PresetChip::new(("host-dpi-preset", index))
        .selected(selected)
        .child(
            Button::new(("host-dpi-select", index))
                .compact()
                .ghost()
                .h_full()
                .label(level.to_string())
                .selected(selected)
                .on_click(move |_, _, cx| {
                    AppState::apply(cx, |state| {
                        state.set_host_dpi(&apply_key, level, Some(index))
                    });
                }),
        )
        .child(
            Button::new(("host-dpi-remove", index))
                .small()
                .ghost()
                .icon(IconName::Close)
                .accessibility_label(remove.clone())
                .tooltip(remove)
                .on_click(move |_, _, cx| {
                    AppState::apply(cx, |state| {
                        state.edit_host_presets(&remove_key, level, Some(index))
                    });
                }),
        )
}
