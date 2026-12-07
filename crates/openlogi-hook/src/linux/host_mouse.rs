//! Input processing for a physical Bluetooth EM11 NL. State belongs to its
//! evdev reader so two mice never share a held thumb or a fractional delta.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::ControlFlow;
use std::os::fd::{AsFd, AsRawFd, RawFd};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Instant, SystemTime};

use evdev::raw_stream::RawDevice;
use evdev::uinput::VirtualDevice;
use evdev::{
    AttributeSet, BusType, Device, EventSummary, EventType, InputEvent, KeyCode, RelativeAxisCode,
    SynchronizationCode,
};
use openlogi_core::binding::ButtonId;
use openlogi_core::config::{HostPointerSettings, HostThumbButton};
use openlogi_core::hid::host_mouse::{linux_input_hid_parent, protoarc, protoarc_address};

use super::wheel::{WheelAxis, WheelEvent};
use super::{Callbacks, HIRES_UNITS_PER_TICK, dispatch, key_to_button};
use crate::host_mouse::ButtonMode;
use crate::{EventDevice, EventDisposition, HookEvent, HostMouseButtons, HostMouseProfile};

mod glide;

/// The synchronized evdev reader fabricates button edges after an overrun.
/// Host gestures need the raw loss marker. A duplicate of the grabbed file
/// description shares its kernel queue and stays attached to the same node.
pub(super) fn run(
    device: &Device,
    source: &EventDevice,
    output: &mut VirtualDevice,
    callbacks: &Callbacks,
    stop: &AtomicBool,
    stop_fd: RawFd,
    path: &Path,
) -> io::Result<()> {
    let mut raw = RawDevice::from_fd(device.as_fd().try_clone_to_owned()?)?;
    let hires = device
        .supported_relative_axes()
        .is_some_and(super::has_hi_res_wheel);
    let mut reader = Reader::new(hires);
    let mut coast = Vec::new();
    while !stop.load(Ordering::Relaxed) {
        match super::wait(raw.as_raw_fd(), stop_fd, reader.deadline()) {
            super::Wake::Stop => break,
            super::Wake::Deadline => {
                reader.coast(Instant::now(), source, callbacks, &mut coast);
                if super::emit_report(output, &mut coast, path).is_break() {
                    break;
                }
            }
            super::Wake::Readable => {
                let events = raw.fetch_events()?;
                let (read_at, wall_at) = (Instant::now(), SystemTime::now());
                for event in events {
                    let now = super::report_time(read_at, wall_at, event.timestamp());
                    if reader
                        .event(
                            event,
                            now,
                            source,
                            callbacks,
                            || device.get_key_state(),
                            |report| super::emit_report(output, report, path),
                        )?
                        .is_break()
                    {
                        return Ok(());
                    }
                }
            }
        }
    }
    Ok(())
}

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
    dropped: bool,
    /// Keys this virtual mouse actually forwarded as down.
    native_down: BTreeSet<KeyCode>,
}

impl Reader {
    pub(super) fn deadline(&self) -> Option<Instant> {
        self.pointing.glide.deadline()
    }

    pub(super) fn coast(
        &mut self,
        now: Instant,
        source: &EventDevice,
        callbacks: &Callbacks,
        out: &mut Vec<InputEvent>,
    ) {
        let profile = source
            .host_mouse
            .as_deref()
            .and_then(|key| (callbacks.pointing)(key));
        self.pointing.update(profile);
        self.pointing.step_glide(now, out);
    }

    pub(super) fn new(hires: bool) -> Self {
        Self {
            pointing: Pointing::new(hires),
            ..Self::default()
        }
    }

    pub(super) fn event(
        &mut self,
        event: InputEvent,
        now: Instant,
        source: &EventDevice,
        callbacks: &Callbacks,
        physical_keys: impl FnOnce() -> io::Result<AttributeSet<KeyCode>>,
        emit: impl FnOnce(&mut Vec<InputEvent>) -> ControlFlow<()>,
    ) -> io::Result<ControlFlow<()>> {
        match event.destructure() {
            EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _) => {
                if self.dropped {
                    return Ok(ControlFlow::Continue(()));
                }
                self.dropped = true;
                self.input.clear();
                self.pointing = Pointing::new(self.pointing.hires);
                (callbacks.event)(HookEvent::MouseReaderStopped);
            }
            EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                if self.dropped {
                    self.reconcile(&physical_keys()?);
                    self.dropped = false;
                } else {
                    let profile = source
                        .host_mouse
                        .as_deref()
                        .and_then(|key| (callbacks.pointing)(key));
                    self.pointing.report(
                        profile,
                        &self.input,
                        now,
                        source,
                        &*callbacks.event,
                        &mut self.output,
                    );
                    self.input.clear();
                }
                // EVIOCGKEY can include a later edge already in this read.
                // Forward each native transition exactly once.
                self.output.retain(|event| match event.destructure() {
                    EventSummary::Key(_, key, 0) => self.native_down.remove(&key),
                    EventSummary::Key(_, key, 1) => self.native_down.insert(key),
                    _ => true,
                });
                return Ok(emit(&mut self.output));
            }
            EventSummary::Synchronization(..) => {}
            _ if !self.dropped => self.input.push(event),
            _ => {}
        }
        Ok(ControlFlow::Continue(()))
    }

    fn reconcile(&mut self, physical: &evdev::AttributeSetRef<KeyCode>) {
        for &key in &self.native_down {
            if !physical.contains(key) {
                self.output
                    .push(InputEvent::new(EventType::KEY.0, key.0, 0));
            }
        }
        for key in physical {
            let was_native = self.native_down.contains(&key);
            if key_to_button(key).is_some_and(ButtonId::is_os_hook_button) {
                // A snapshot says nothing about the down edge's binding.
                // Its up can end a genuine native hold, never a mapped action.
                self.pointing.recovered.insert(key, was_native);
            } else if !was_native {
                self.output
                    .push(InputEvent::new(EventType::KEY.0, key.0, 1));
            }
        }
    }
}

#[derive(Default)]
struct Pointing {
    glide: glide::WheelGlide,
    hires: bool,
    profile: Option<HostMouseProfile>,
    thumbs: [Thumb; 2],
    gestures: BTreeSet<ButtonId>,
    recovered: BTreeMap<KeyCode, bool>,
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

    fn update(&mut self, next: Option<HostMouseProfile>) {
        let unchanged = match (&self.profile, &next) {
            (Some(old), Some(new)) => Arc::ptr_eq(&old.pointing, &new.pointing) && old == new,
            (None, None) => true,
            _ => false,
        };
        if unchanged {
            return;
        }
        self.glide.clear();
        if self.profile.as_ref().and_then(|profile| profile.momentum)
            != next.as_ref().and_then(|profile| profile.momentum)
        {
            self.wheel[0] = WheelCarry::default();
        }
        if let Some((old, new)) = self
            .profile
            .as_ref()
            .zip(next.as_ref())
            .filter(|(old, new)| old.pointing == new.pointing)
        {
            // A different app or tap binding cannot receive the old click.
            // Per-device movement and a physically held modifier still apply.
            for (button, thumb) in [HostThumbButton::Back, HostThumbButton::Forward]
                .into_iter()
                .zip(&mut self.thumbs)
            {
                if old.buttons.mode(button.button_id()) != new.buttons.mode(button.button_id())
                    && !matches!(thumb, Thumb::Up)
                {
                    *thumb = Thumb::Canceled;
                } else if matches!(thumb, Thumb::Pending(_)) {
                    *thumb = Thumb::Used;
                }
                if redirects_wheel(button, *old.pointing, old.buttons)
                    != redirects_wheel(button, *new.pointing, new.buttons)
                {
                    self.wheel = Default::default();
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
        profile: Option<HostMouseProfile>,
        input: &[InputEvent],
        now: Instant,
        source: &EventDevice,
        cb: &dyn Fn(HookEvent) -> EventDisposition,
        out: &mut Vec<InputEvent>,
    ) {
        self.update(profile);
        let settings = self
            .profile
            .as_ref()
            .map_or_else(HostPointerSettings::default, |profile| *profile.pointing);
        let buttons = self
            .profile
            .as_ref()
            .map_or_else(HostMouseButtons::default, |profile| profile.buttons);
        let precision_latched = self
            .profile
            .as_ref()
            .is_some_and(|profile| profile.precision_latched);
        if settings == HostPointerSettings::default()
            && self
                .profile
                .as_ref()
                .is_none_or(|profile| profile.momentum.is_none())
            && !precision_latched
            && buttons == HostMouseButtons::default()
            && self.gestures.is_empty()
            && self.recovered.is_empty()
            && self.thumbs.iter().all(|thumb| matches!(thumb, Thumb::Up))
        {
            out.extend(input.iter().filter_map(|&event| forward(event, source, cb)));
            return;
        }
        let hi_res = input.iter().any(|&event| {
            matches!(WheelEvent::try_from(event), Ok(WheelEvent::HiRes(WheelAxis::Vertical, value)) if value != 0)
        });
        let mut report_horizontal = None;
        let mut delta = [0_i32; 2];
        for &event in input {
            match event.destructure() {
                EventSummary::Key(_, key, _) => {
                    self.glide.clear();
                    flush_gesture_motion(&mut delta, source, cb);
                    self.key_edge(key, event, settings, source, cb, out);
                }
                EventSummary::RelativeAxis(
                    _,
                    axis @ (RelativeAxisCode::REL_X | RelativeAxisCode::REL_Y),
                    _,
                ) => self.pointer_motion(event, axis, settings, precision_latched, &mut delta, out),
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
                            *report_horizontal.get_or_insert_with(|| {
                                let mut used = false;
                                for thumb in [HostThumbButton::Back, HostThumbButton::Forward] {
                                    if redirects_wheel(thumb, settings, buttons) {
                                        used |= self.use_thumb(Some(thumb));
                                    }
                                }
                                used
                            })
                        };
                        self.scroll(event, wheel, hi_res, horizontal, now, out);
                    }
                    _ => out.extend(forward(event, source, cb)),
                },
            }
        }
        flush_gesture_motion(&mut delta, source, cb);
        self.step_glide(now, out);
    }

    fn step_glide(&mut self, now: Instant, out: &mut Vec<InputEvent>) {
        let units = self.glide.step(now);
        if units != 0 {
            self.emit_wheel_units(false, units, out);
        }
    }

    fn pointer_motion(
        &mut self,
        event: InputEvent,
        axis: RelativeAxisCode,
        settings: HostPointerSettings,
        precision_latched: bool,
        delta: &mut [i32; 2],
        out: &mut Vec<InputEvent>,
    ) {
        let value = event.value();
        let slot = usize::from(axis == RelativeAxisCode::REL_Y);
        if !self.gestures.is_empty() {
            delta[slot] = delta[slot].saturating_add(value);
        }
        let precision =
            (value != 0 && self.use_thumb(settings.precision_button)) || precision_latched;
        let (gain, divisor) = settings.motion_ratio(precision);
        if gain == divisor && self.motion[slot] == 0 {
            out.push(event);
        } else {
            let value = divide_with_carry(i64::from(value) * gain, divisor, &mut self.motion[slot]);
            push_axis(out, axis, bounded(value));
        }
    }

    fn key_edge(
        &mut self,
        key: KeyCode,
        event: InputEvent,
        settings: HostPointerSettings,
        source: &EventDevice,
        cb: &dyn Fn(HookEvent) -> EventDisposition,
        out: &mut Vec<InputEvent>,
    ) {
        if let Some(was_native) = self.recovered.remove(&key) {
            match event.value() {
                0 => {
                    if was_native {
                        out.push(event);
                    }
                    return;
                }
                1 => {
                    // A known new down can already be in the raw batch when
                    // the recovery ioctl reports this key held.
                    if was_native {
                        out.extend([InputEvent::new(EventType::KEY.0, key.0, 0), sync()]);
                    }
                }
                _ => {
                    self.recovered.insert(key, was_native);
                    return;
                }
            }
        }
        let buttons = self
            .profile
            .as_ref()
            .map_or_else(HostMouseButtons::default, |profile| profile.buttons);
        if let Some(id) = key_to_button(key) {
            if event.value() == 0 {
                self.gestures.remove(&id);
            } else if event.value() == 1 && buttons.mode(id) == ButtonMode::Gesture {
                self.gestures.insert(id);
            }
        }
        if let Some(thumb) = thumb_for(key) {
            let mode = buttons.mode(thumb.button_id());
            let reserve = matches!(mode, ButtonMode::Tap | ButtonMode::WheelHold)
                && (settings.precision_button == Some(thumb)
                    || redirects_wheel(thumb, settings, buttons));
            self.thumb_edge(thumb, event, reserve, source, cb, out);
        } else {
            out.extend(forward(event, source, cb));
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
        reserve: bool,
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
            if value == 1 && reserve {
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
        now: Instant,
        out: &mut Vec<InputEvent>,
    ) {
        // Once the wheel can redirect, native detents span two output axes.
        // Derive each axis's coarse counts from its own emitted distance.
        let buttons = self
            .profile
            .as_ref()
            .map_or_else(HostMouseButtons::default, |profile| profile.buttons);
        let settings = self
            .profile
            .as_ref()
            .map_or_else(HostPointerSettings::default, |profile| *profile.pointing);
        let momentum = self
            .profile
            .as_ref()
            .and_then(|profile| profile.momentum)
            .filter(|_| !horizontal);
        if momentum.is_none()
            && ![HostThumbButton::Back, HostThumbButton::Forward]
                .into_iter()
                .any(|button| redirects_wheel(button, settings, buttons))
            && !settings.reverse_scroll
            && settings.scroll_speed.percent() == 100
        {
            out.push(event);
            return;
        }
        let Some(units) = physical_units(wheel, hi_res) else {
            return;
        };
        let gain = i32::from(settings.scroll_speed.percent())
            * if settings.reverse_scroll { -1 } else { 1 };
        if let Some(params) = momentum {
            self.glide
                .turn(bounded(units), f64::from(gain) / 100.0, params, now);
        } else if horizontal && units != 0 {
            self.glide.clear();
        }
        let gain = i64::from(gain);
        let (gain, divisor) = momentum.map_or((gain, 100), |params| {
            // A resolved per-notch distance is a small whole number in reference pixels.
            #[expect(
                clippy::cast_possible_truncation,
                reason = "resolved from a u16 and clamped to 16..=52 pixels"
            )]
            let distance = params.pixels_per_notch() as i64;
            (
                gain * distance,
                100 * i64::from(
                    openlogi_core::config::MomentumScrolling::default().pixels_per_notch,
                ),
            )
        });
        let carry = &mut self.wheel[usize::from(horizontal)];
        let high = bounded(divide_with_carry(
            units * gain,
            divisor,
            &mut carry.fraction,
        ));
        self.emit_wheel_units(horizontal, high, out);
    }

    fn emit_wheel_units(&mut self, horizontal: bool, high: i32, out: &mut Vec<InputEvent>) {
        let carry = &mut self.wheel[usize::from(horizontal)];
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

fn physical_units(wheel: WheelEvent, hi_res: bool) -> Option<i64> {
    match wheel {
        WheelEvent::HiRes(_, value) => Some(i64::from(value)),
        WheelEvent::LowRes(_, _) if hi_res => None,
        WheelEvent::LowRes(_, value) => Some(i64::from(value) * i64::from(HIRES_UNITS_PER_TICK)),
    }
}

fn redirects_wheel(
    button: HostThumbButton,
    settings: HostPointerSettings,
    buttons: HostMouseButtons,
) -> bool {
    match buttons.mode(button.button_id()) {
        ButtonMode::WheelHold => true,
        ButtonMode::Tap => settings.horizontal_button == Some(button),
        ButtonMode::Immediate | ButtonMode::Gesture => false,
    }
}

/// Keep X and Y from one piece of a report together for diagonal rejection.
/// A physical button edge separates motion before and after the edge.
fn flush_gesture_motion(
    delta: &mut [i32; 2],
    source: &EventDevice,
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) {
    if *delta != [0; 2]
        && let Some(identity) = &source.host_mouse
    {
        cb(HookEvent::HostMouseMotion {
            identity: Arc::clone(identity),
            delta: std::mem::take(delta),
        });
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
