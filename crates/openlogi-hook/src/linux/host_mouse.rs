//! Host-only mice bypass Logitech wheel and button processing. The desktop
//! gets their original movement, scroll reports and unmapped button edges.

use std::path::Path;
use std::sync::Arc;

use evdev::{BusType, Device, EventSummary, InputEvent};
use openlogi_core::hid::host_mouse::{linux_input_hid_parent, protoarc, protoarc_address};

use super::{dispatch, key_to_button};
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

pub(super) fn forward(
    event: InputEvent,
    source: &EventDevice,
    cb: &dyn Fn(HookEvent) -> EventDisposition,
) -> Option<InputEvent> {
    if let EventSummary::Key(_, key, _) = event.destructure()
        && key_to_button(key).is_some_and(openlogi_core::binding::ButtonId::is_os_hook_button)
    {
        return dispatch(event, false, false, source, cb);
    }
    Some(event)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MouseEvent;
    use evdev::{EventType, KeyCode, RelativeAxisCode};
    use openlogi_core::binding::ButtonId;

    #[test]
    fn only_middle_back_forward_can_be_suppressed() {
        let source = EventDevice {
            host_mouse: Some("stable:test-mouse".into()),
            ..EventDevice::default()
        };
        for (key, button) in [
            (KeyCode::BTN_MIDDLE, ButtonId::MiddleClick),
            (KeyCode::BTN_SIDE, ButtonId::Back),
            (KeyCode::BTN_EXTRA, ButtonId::Forward),
        ] {
            for value in [1, 0] {
                let event = InputEvent::new(EventType::KEY.0, key.0, value);
                assert!(forward(event, &source, &|received| {
                    assert!(matches!(received, HookEvent::Mouse(MouseEvent::Button { id, pressed, device: Some(ref d), .. }) if id == button && pressed == (value == 1) && d == &source));
                    EventDisposition::Suppress
                }).is_none());
                assert_eq!(
                    forward(event, &source, &|_| EventDisposition::PassThrough),
                    Some(event)
                );
            }
        }
        for event in [
            InputEvent::new(EventType::KEY.0, KeyCode::BTN_LEFT.0, 1),
            InputEvent::new(EventType::KEY.0, KeyCode::BTN_RIGHT.0, 0),
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_X.0, -5),
            InputEvent::new(EventType::RELATIVE.0, RelativeAxisCode::REL_WHEEL.0, -1),
            InputEvent::new(
                EventType::RELATIVE.0,
                RelativeAxisCode::REL_WHEEL_HI_RES.0,
                -120,
            ),
        ] {
            assert_eq!(
                forward(event, &source, &|_| panic!(
                    "native input consulted button bindings"
                )),
                Some(event)
            );
        }
    }
}
