//! Input processing for a physical Bluetooth EM11 NL. State belongs to its
//! evdev reader so two mice never share a held thumb or a fractional delta.

use std::ops::ControlFlow;
use std::path::Path;
use std::sync::Arc;

use evdev::{
    BusType, Device, EventSummary, EventType, InputEvent, KeyCode, RelativeAxisCode,
    SynchronizationCode,
};
use openlogi_core::binding::ButtonId;
use openlogi_core::config::{HostPointerSettings, HostThumbButton};
use openlogi_core::hid::host_mouse::{linux_input_hid_parent, protoarc, protoarc_address};

use super::wheel::{WheelAxis, WheelEvent};
use super::{Callbacks, HIRES_UNITS_PER_TICK, dispatch, key_to_button};
use crate::{EventDevice, EventDisposition, HookEvent};

pub(super) fn identity(path: &Path, device: &Device) -> Option<Arc<str>> {
    let id = device.input_id();
    if id.bus_type() != BusType::BUS_BLUETOOTH || (id.vendor(), id.product()) != protoarc::PRODUCT {
        return None;
    }
    let parent = linux_input_hid_parent(path.file_name()?)?;
    let address = protoarc_address(&parent, device.name()?, device.unique_name())?;
    Some(Arc::from(address.identity))
}

/// A redirected legacy wheel remains legacy. A high-resolution wheel
/// provides both fine movement and whole detents on its new axis.
pub(super) fn output_axes(
    input: &evdev::AttributeSetRef<RelativeAxisCode>,
) -> evdev::AttributeSet<RelativeAxisCode> {
    let mut output: evdev::AttributeSet<_> = input.iter().collect();
    output.insert(RelativeAxisCode::REL_HWHEEL);
    if super::has_hi_res_wheel(input) {
        output.insert(RelativeAxisCode::REL_HWHEEL_HI_RES);
    }
    output
}

fn forward(
    event: InputEvent,
    source: &EventDevice,
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) -> Option<InputEvent> {
    if let EventSummary::Key(_, key, _) = event.destructure()
        && key_to_button(key).is_some_and(ButtonId::is_os_hook_button)
    {
        return dispatch(event, false, false, source, cb);
    }
    Some(event)
}

/// Buffer one physical report: the legacy wheel count can precede its
/// high-resolution companion and both describe the same movement.
#[derive(Default)]
pub(super) struct Reader {
    input: Vec<InputEvent>,
    output: Vec<InputEvent>,
    pointing: Pointing,
}

impl Reader {
    pub(super) fn new(hires: bool) -> Self {
        Self {
            pointing: Pointing::new(hires),
            ..Self::default()
        }
    }

    pub(super) fn event(
        &mut self,
        event: InputEvent,
        source: &EventDevice,
        callbacks: &Callbacks,
        emit: impl FnOnce(&mut Vec<InputEvent>) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        match event.destructure() {
            EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _) => {
                self.input.clear();
                self.pointing.update(None);
            }
            EventSummary::Synchronization(..) => {
                let profile = source
                    .host_mouse
                    .as_deref()
                    .and_then(|key| (callbacks.pointing)(key));
                self.pointing.report(
                    profile,
                    &self.input,
                    source,
                    &*callbacks.event,
                    &mut self.output,
                );
                self.input.clear();
                return emit(&mut self.output);
            }
            _ => self.input.push(event),
        }
        ControlFlow::Continue(())
    }
}

#[derive(Default)]
struct Pointing {
    hires: bool,
    profile: Option<Arc<HostPointerSettings>>,
    thumbs: [Thumb; 2],
    motion: [i64; 2],
    wheel: [WheelCarry; 2],
}

/// A reserved thumb sends no button-down until its release proves it was a
/// tap. A canceled reservation still owns its up edge, even after disable.
#[derive(Default)]
enum Thumb {
    #[default]
    Up,
    Pending(InputEvent),
    Used,
    Canceled,
}

#[derive(Default)]
struct WheelCarry {
    fraction: i64,
    units: i64,
}

impl Pointing {
    fn new(hires: bool) -> Self {
        Self {
            hires,
            ..Self::default()
        }
    }

    fn update(&mut self, next: Option<Arc<HostPointerSettings>>) {
        let unchanged = match (&self.profile, &next) {
            (Some(old), Some(new)) => Arc::ptr_eq(old, new),
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        if self.profile.as_deref() == next.as_deref() {
            // A different app or tap binding cannot receive the old click.
            // Per-device movement and a physically held modifier still apply.
            for thumb in &mut self.thumbs {
                if matches!(thumb, Thumb::Pending(_)) {
                    *thumb = Thumb::Used;
                }
            }
        } else {
            for thumb in &mut self.thumbs {
                if !matches!(thumb, Thumb::Up) {
                    *thumb = Thumb::Canceled;
                }
            }
            self.motion = [0; 2];
            self.wheel = Default::default();
        }
        self.profile = next;
    }

    fn report(
        &mut self,
        profile: Option<Arc<HostPointerSettings>>,
        input: &[InputEvent],
        source: &EventDevice,
        cb: &dyn Fn(HookEvent) -> EventDisposition,
        out: &mut Vec<InputEvent>,
    ) {
        self.update(profile);
        let settings = self.profile.as_deref().copied().unwrap_or_default();
        if settings == HostPointerSettings::default()
            && self.thumbs.iter().all(|thumb| matches!(thumb, Thumb::Up))
        {
            out.extend(input.iter().filter_map(|&event| forward(event, source, cb)));
            return;
        }
        let hi_res = input.iter().any(|&event| {
            matches!(WheelEvent::try_from(event), Ok(WheelEvent::HiRes(WheelAxis::Vertical, value)) if value != 0)
        });
        let mut report_horizontal = None;
        for &event in input {
            match event.destructure() {
                EventSummary::Key(_, key, _) => {
                    if let Some(thumb) = thumb_for(key) {
                        self.thumb_edge(thumb, event, settings, source, cb, out);
                    } else {
                        out.extend(forward(event, source, cb));
                    }
                }
                EventSummary::RelativeAxis(
                    _,
                    axis @ (RelativeAxisCode::REL_X | RelativeAxisCode::REL_Y),
                    value,
                ) => {
                    let precision = value != 0 && self.use_thumb(settings.precision_button);
                    let gain = i64::from(settings.pointer_speed.percent())
                        * if precision {
                            i64::from(settings.precision_speed.percent())
                        } else {
                            100
                        };
                    let slot = usize::from(axis == RelativeAxisCode::REL_Y);
                    if gain == 10_000 && self.motion[slot] == 0 {
                        out.push(event);
                    } else {
                        let value = divide_with_carry(
                            i64::from(value) * gain,
                            10_000,
                            &mut self.motion[slot],
                        );
                        push_axis(out, axis, bounded(value));
                    }
                }
                _ => match WheelEvent::try_from(event) {
                    Ok(
                        wheel @ (WheelEvent::LowRes(WheelAxis::Vertical, _)
                        | WheelEvent::HiRes(WheelAxis::Vertical, _)),
                    ) => {
                        // A legacy count and its hi-res companion are one turn,
                        // even if a button edge falls between them in this frame.
                        let horizontal = if event.value() == 0 {
                            report_horizontal.unwrap_or(false)
                        } else {
                            *report_horizontal
                                .get_or_insert_with(|| self.use_thumb(settings.horizontal_button))
                        };
                        self.scroll(event, wheel, hi_res, horizontal, settings, out);
                    }
                    _ => out.extend(forward(event, source, cb)),
                },
            }
        }
    }

    fn thumb(&mut self, button: HostThumbButton) -> &mut Thumb {
        &mut self.thumbs[usize::from(button == HostThumbButton::Forward)]
    }

    fn use_thumb(&mut self, role: Option<HostThumbButton>) -> bool {
        let Some(thumb) = role.map(|button| self.thumb(button)) else {
            return false;
        };
        if matches!(thumb, Thumb::Pending(_) | Thumb::Used) {
            *thumb = Thumb::Used;
            true
        } else {
            false
        }
    }

    fn thumb_edge(
        &mut self,
        button: HostThumbButton,
        event: InputEvent,
        settings: HostPointerSettings,
        source: &EventDevice,
        cb: &dyn Fn(HookEvent) -> EventDisposition,
        out: &mut Vec<InputEvent>,
    ) {
        let thumb = self.thumb(button);
        let value = event.value();
        if value == 0 {
            match std::mem::take(thumb) {
                Thumb::Up => out.extend(forward(event, source, cb)),
                Thumb::Pending(down) => {
                    if let Some(down) = forward(down, source, cb) {
                        // libinput must observe a pressed frame before the released frame.
                        out.extend([down, sync()]);
                    }
                    out.extend(forward(event, source, cb));
                }
                Thumb::Used | Thumb::Canceled => {}
            }
        } else if matches!(thumb, Thumb::Up) {
            if value == 1
                && (settings.precision_button == Some(button)
                    || settings.horizontal_button == Some(button))
            {
                *thumb = Thumb::Pending(event);
            } else {
                out.extend(forward(event, source, cb));
            }
        }
    }

    fn scroll(
        &mut self,
        event: InputEvent,
        wheel: WheelEvent,
        hi_res: bool,
        horizontal: bool,
        settings: HostPointerSettings,
        out: &mut Vec<InputEvent>,
    ) {
        // Once the wheel can redirect, native detents span two output axes.
        // Derive each axis's coarse counts from its own emitted distance.
        if settings.horizontal_button.is_none()
            && !settings.reverse_scroll
            && settings.scroll_speed.percent() == 100
        {
            out.push(event);
            return;
        }
        let units = match wheel {
            WheelEvent::HiRes(_, value) => i64::from(value),
            WheelEvent::LowRes(_, _) if hi_res => return,
            WheelEvent::LowRes(_, value) => i64::from(value) * i64::from(HIRES_UNITS_PER_TICK),
        };
        let gain = i64::from(settings.scroll_speed.percent())
            * if settings.reverse_scroll { -1 } else { 1 };
        let carry = &mut self.wheel[usize::from(horizontal)];
        let high = bounded(divide_with_carry(units * gain, 100, &mut carry.fraction));
        let low = divide_with_carry(
            i64::from(high),
            i64::from(HIRES_UNITS_PER_TICK),
            &mut carry.units,
        );
        let axis = if horizontal {
            WheelAxis::Horizontal
        } else {
            WheelAxis::Vertical
        };
        if self.hires {
            push_axis(out, axis.hi_res_code(), high);
        }
        push_axis(out, axis.low_res_code(), bounded(low));
    }
}

fn thumb_for(key: KeyCode) -> Option<HostThumbButton> {
    let id = key_to_button(key)?;
    [HostThumbButton::Back, HostThumbButton::Forward]
        .into_iter()
        .find(|thumb| thumb.button_id() == id)
}

/// Truncating division keeps the unreported distance signed. Reversing
/// direction cancels fractional movement before creating a new count.
fn divide_with_carry(value: i64, denominator: i64, carry: &mut i64) -> i64 {
    let total = value + *carry;
    *carry = total % denominator;
    total / denominator
}

fn bounded(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

fn push_axis(out: &mut Vec<InputEvent>, axis: RelativeAxisCode, value: i32) {
    if value != 0 {
        out.push(InputEvent::new(EventType::RELATIVE.0, axis.0, value));
    }
}

fn sync() -> InputEvent {
    InputEvent::new(
        EventType::SYNCHRONIZATION.0,
        SynchronizationCode::SYN_REPORT.0,
        0,
    )
}

#[cfg(test)]
mod tests;
