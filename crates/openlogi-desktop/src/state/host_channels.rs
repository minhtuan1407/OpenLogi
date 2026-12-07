//! Local channel labels for the selected ProtoArc.

use openlogi_core::config::{HostChannel, HostChannelLabels};

use super::{AppState, DeviceKey, StateEvent, StateEvents};

impl AppState {
    pub(crate) fn current_host_channel_labels(&self) -> Option<(DeviceKey, HostChannelLabels)> {
        let record = self
            .current_record()
            .filter(|record| record.is_host_mouse())?;
        let labels = self
            .config
            .devices
            .get(record.persistent_config_key()?)
            .map_or_else(HostChannelLabels::default, |device| {
                device.host_channel_labels.clone()
            });
        Some((record.device_key(), labels))
    }

    /// A dialog can outlive a selection change. Only its original mouse can receive the edit.
    pub(crate) fn commit_host_channel_label(
        &mut self,
        key: &DeviceKey,
        channel: HostChannel,
        value: &str,
    ) -> StateEvents {
        let Some((selected, mut labels)) = self.current_host_channel_labels() else {
            return StateEvents::none();
        };
        if &selected != key || labels.label(channel).unwrap_or_default() == value.trim() {
            return StateEvents::none();
        }
        labels.set_label(channel, value);
        self.config.edit(|config| {
            config
                .devices
                .entry(key.as_str().to_owned())
                .or_default()
                .host_channel_labels = labels;
        });
        self.persist_config("host channel label");
        StateEvent::DeviceConfigChanged(selected).into()
    }
}
