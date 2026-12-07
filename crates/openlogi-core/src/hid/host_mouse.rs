//! Identity shared by Linux hidraw discovery and the evdev input hook.

use crate::device::{Capabilities, DeviceKind, RawDeviceAddress, StandaloneDevice};
pub use openlogi_device_registry::protoarc;
use sha2::{Digest as _, Sha256};

/// Name of the physical HID parent of one Linux evdev node. A uinput copy
/// can repeat the bus ID and product name, but lacks this parent.
#[cfg(all(target_os = "linux", feature = "fs"))]
#[must_use]
pub fn linux_input_hid_parent(event: &std::ffi::OsStr) -> Option<String> {
    let path = std::path::Path::new("/sys/class/input")
        .join(event)
        .join("device/device")
        .canonicalize()
        .ok()?;
    Some(path.file_name()?.to_str()?.to_owned())
}

/// Identify the physical Bluetooth mouse using its HID parent and kernel
/// unique ID. Both hidraw and evdev expose this ID, including after a replug.
/// Only its digest enters inventory, config, or input events.
#[must_use]
pub fn protoarc_address(
    hid_parent: &str,
    name: &str,
    unique: Option<&str>,
) -> Option<RawDeviceAddress> {
    if name != protoarc::NAME || !protoarc::matches_linux_hid_parent(hid_parent) {
        return None;
    }
    let unique = unique?.trim();
    let mut address = [0; 6];
    let mut bytes = unique.split(':');
    for byte in &mut address {
        let text = bytes.next()?;
        if text.len() != 2 || !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        *byte = u8::from_str_radix(text, 16).ok()?;
    }
    if bytes.next().is_some() || address == [0; 6] {
        return None;
    }
    let digest = Sha256::digest(address);
    Some(RawDeviceAddress {
        vendor_id: protoarc::PRODUCT.0,
        product_id: protoarc::PRODUCT.1,
        usage_page: protoarc::MOUSE_COLLECTION.0,
        usage_id: protoarc::MOUSE_COLLECTION.1,
        identity: format!("stable:{digest:x}"),
    })
}

/// Inventory for the EM11 NL's verified host-side controls. A Bluetooth HID
/// unique ID is not a product serial number.
#[must_use]
pub fn protoarc_device(address: RawDeviceAddress) -> StandaloneDevice {
    StandaloneDevice {
        address,
        display_name: protoarc::NAME.into(),
        manufacturer: Some("ProtoArc".into()),
        serial_number: None,
        unit_id: [0; 4],
        kind: DeviceKind::Mouse,
        online: true,
        capabilities: Some(Capabilities::default()),
        light_capabilities: None,
        driver_id: protoarc::PROTOARC_EM11_NL_DRIVER_ID.into(),
        registry_model_id: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device_order::DeviceStableId;
    use crate::hid::DIRECT_DEVICE_INDEX;

    #[test]
    fn a_new_kernel_instance_keeps_its_settings_and_hides_the_bluetooth_address() {
        let mouse = |parent, unique| {
            protoarc_address(parent, "ProtoArc EM11 NL", Some(unique))
                .map(protoarc_device)
                .unwrap()
        };
        let first = mouse("0005:25A7:FAA0.0004", "02:00:00:00:ab:01");
        let again = mouse("0005:25A7:FAA0.0018", "02:00:00:00:AB:01");
        let other = mouse("0005:25A7:FAA0.0019", "02:00:00:00:AB:02");
        let key = |device: &StandaloneDevice| {
            DeviceStableId::from_parts(
                Some(&device.route()),
                DIRECT_DEVICE_INDEX,
                device.serial_number.as_deref(),
                device.unit_id,
            )
            .physical_key()
            .unwrap()
        };
        assert_eq!(key(&first), key(&again));
        assert_ne!(key(&first), key(&other));
        assert!(!key(&first).as_str().contains("02:00:"));
        assert_eq!(first.serial_number, None);
        assert_eq!(first.registry_model_id, None);
        assert_eq!(first.capabilities, Some(Capabilities::default()));
    }

    #[test]
    fn an_unidentified_or_lookalike_mouse_cannot_claim_the_driver() {
        for unique in [
            None,
            Some(""),
            Some("00:00:00:00:00:00"),
            Some("+2:00:00:00:00:01"),
            Some("other"),
        ] {
            assert!(protoarc_address("0005:25A7:FAA0.0001", "ProtoArc EM11 NL", unique).is_none());
        }
        assert!(
            protoarc_address(
                "0005:25A7:FAA0.0001",
                "Other Mouse",
                Some("02:00:00:00:00:01")
            )
            .is_none()
        );
    }
}
