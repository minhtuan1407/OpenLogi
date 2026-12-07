//! The Bluetooth ProtoArc EM11 NL's standard mouse interface.

/// Stable identifier used for the host driver and its model.
pub const PROTOARC_EM11_NL_DRIVER_ID: &str = "protoarc-em11-nl";
/// Name reported by the EM11 NL Bluetooth HID descriptor.
pub const NAME: &str = "ProtoArc EM11 NL";
/// Bluetooth vendor and product IDs.
pub const PRODUCT: (u16, u16) = (0x25a7, 0xfaa0);
/// Generic Desktop / Mouse top-level collection.
pub const MOUSE_COLLECTION: (u16, u16) = (1, 2);

/// Whether a HID interface has the EM11 NL mouse's product and collection.
#[must_use]
pub fn matches_mouse_collection(vid: u16, pid: u16, page: u16, usage: u16) -> bool {
    (vid, pid) == PRODUCT && (page, usage) == MOUSE_COLLECTION
}

/// Whether a Linux HID parent names this Bluetooth product. A uinput event
/// node has no such parent, even when its creator copied the input IDs.
#[must_use]
pub fn matches_linux_hid_parent(name: &str) -> bool {
    let Some((ids, instance)) = name.split_once('.') else {
        return false;
    };
    let mut fields = ids.split(':');
    let mut next = || u16::from_str_radix(fields.next()?, 16).ok();
    let ids = (next(), next(), next());
    ids == (Some(0x0005), Some(PRODUCT.0), Some(PRODUCT.1))
        && fields.next().is_none()
        && !instance.is_empty()
        && instance.bytes().all(|ch| ch.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_bluetooth_em11_mouse_collection_matches() {
        assert!(matches_mouse_collection(0x25a7, 0xfaa0, 1, 2));
        assert!(!matches_mouse_collection(0x25a7, 0xfaa0, 1, 6));
        assert!(!matches_mouse_collection(0x25a7, 0xfaa1, 1, 2));
        assert!(!matches_mouse_collection(0x046d, 0xfaa0, 1, 2));
        assert!(matches_linux_hid_parent("0005:25A7:FAA0.003B"));
        assert!(!matches_linux_hid_parent("0003:25A7:FAA0.003B"));
        assert!(!matches_linux_hid_parent("input55"));
    }
}
