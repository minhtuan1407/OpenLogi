//! Local labels for the physical channels of a ProtoArc EM11 NL.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The three positions selected by the mouse's channel button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HostChannel {
    /// The bundled 2.4 GHz receiver.
    #[serde(rename = "receiver")]
    Receiver,
    /// The first Bluetooth channel.
    #[serde(rename = "bluetooth_1")]
    Bluetooth1,
    /// The second Bluetooth channel.
    #[serde(rename = "bluetooth_2")]
    Bluetooth2,
}

impl HostChannel {
    /// Channels in display order.
    pub const ALL: [Self; 3] = [Self::Receiver, Self::Bluetooth1, Self::Bluetooth2];
}

/// Personal notes about a device's channels, saved on the local computer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<HostChannel, String>")]
pub struct HostChannelLabels(BTreeMap<HostChannel, String>);

impl HostChannelLabels {
    /// Whether every channel is unnamed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The user's label for this channel, if any.
    #[must_use]
    pub fn label(&self, channel: HostChannel) -> Option<&str> {
        self.0.get(&channel).map(String::as_str)
    }

    /// Store a trimmed label. A blank label removes the previous note.
    pub fn set_label(&mut self, channel: HostChannel, value: &str) {
        let value = value.trim();
        if value.is_empty() {
            self.0.remove(&channel);
        } else {
            self.0.insert(channel, value.to_owned());
        }
    }
}

impl From<BTreeMap<HostChannel, String>> for HostChannelLabels {
    fn from(raw: BTreeMap<HostChannel, String>) -> Self {
        let mut labels = Self::default();
        for (channel, label) in raw {
            labels.set_label(channel, &label);
        }
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::DeviceConfig;

    #[test]
    fn host_channel_labels_are_optional_and_round_trip_by_slot() {
        let mut device: DeviceConfig = toml::from_str("").expect("legacy device");
        assert!(device.host_channel_labels.is_empty());
        assert!(
            !toml::to_string(&device)
                .unwrap()
                .contains("host_channel_labels")
        );
        let source = "[host_channel_labels]\nreceiver = '  '\nbluetooth_1 = '  Bàn làm việc  '\n";
        device = toml::from_str(source).expect("typed channel labels");
        assert_eq!(
            device.host_channel_labels.label(HostChannel::Receiver),
            None
        );
        assert_eq!(
            device.host_channel_labels.label(HostChannel::Bluetooth2),
            None
        );
        assert_eq!(
            device.host_channel_labels.label(HostChannel::Bluetooth1),
            Some("Bàn làm việc")
        );
        let saved = toml::to_string(&device).unwrap();
        assert!(saved.contains("bluetooth_1 = \"Bàn làm việc\""));
        assert_eq!(toml::from_str::<DeviceConfig>(&saved).unwrap(), device);
        device
            .host_channel_labels
            .set_label(HostChannel::Bluetooth1, " ");
        assert!(
            !toml::to_string(&device)
                .unwrap()
                .contains("host_channel_labels")
        );
        toml::from_str::<DeviceConfig>("[host_channel_labels]\nbluetooth_3 = 'Extra'")
            .expect_err("the mouse has only two Bluetooth channels");
    }
}
