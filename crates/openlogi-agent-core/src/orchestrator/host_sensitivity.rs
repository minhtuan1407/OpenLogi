//! Button-controlled software sensitivity for Linux host-managed mice.

use std::path::Path;

use openlogi_core::config::{
    Config, ConfigEdit, ConfigError, ConfigRevision, HostPointerSettings, HostPreset,
    host_dpi_presets,
};

use super::Orchestrator;

impl Orchestrator {
    /// The saved settings, with any momentary low-DPI hold applied only to the reader.
    pub(super) fn effective_host_pointer(&self, key: &str) -> HostPointerSettings {
        let Some(device) = self.config.devices.get(key) else {
            return HostPointerSettings::default();
        };
        let mut settings = device.host_pointer;
        if self.host_dpi_shifts.contains(key)
            && let Some(calibration) = &mut settings.calibration
            && let Some(low) = host_dpi_presets(&device.dpi_presets).into_iter().min()
        {
            calibration.effective_dpi = low;
        }
        settings
    }

    fn manages_host_mouse(&self, key: &str) -> bool {
        self.config.device_enabled(key)
            && self.devices.iter().any(|device| {
                device.online && device.config_key == key && device.host_mouse_identity().is_some()
            })
    }

    /// Switch a host mouse between its precision setting and full speed.
    pub fn toggle_host_precision(&mut self, key: &str) {
        if self.manages_host_mouse(key) {
            if !self.host_precision_latches.remove(key) {
                self.host_precision_latches.insert(key.to_owned());
            }
            self.publish_hook_maps(self.hook_maps_for(self.hook_mouse()));
        }
    }

    /// Publish a host mouse's first shift press or final release. Nothing is saved.
    pub fn hold_host_dpi_shift(&mut self, key: &str, held: bool) {
        let changed = if held {
            self.manages_host_mouse(key)
                && self.config.devices.get(key).is_some_and(|device| {
                    device.host_pointer.calibration.is_some()
                        && !host_dpi_presets(&device.dpi_presets).is_empty()
                })
                && self.host_dpi_shifts.insert(key.to_owned())
        } else {
            self.host_dpi_shifts.remove(key)
        };
        if changed {
            self.publish_hook_maps(self.hook_maps_for(self.hook_mouse()));
        }
    }
}

/// Revisions bounding a saved edit of one mouse's software sensitivity.
pub struct SavedHostPreset {
    key: String,
    before: ConfigRevision,
    after: ConfigRevision,
}

impl SavedHostPreset {
    /// Install just this host edit when the agent and file still bracket it.
    /// If somebody else changed the file, reload their complete configuration.
    pub fn publish(
        self,
        orchestrator: &mut Orchestrator,
        latest: Config,
        revision: ConfigRevision,
    ) {
        let live = orchestrator
            .observable
            .read(|snapshot| snapshot.config_revision);
        let was_latched = orchestrator.host_precision_latches.remove(&self.key);
        if live == revision {
            // Selecting the current preset also exits precision mode.
            if was_latched {
                orchestrator
                    .publish_hook_maps(orchestrator.hook_maps_for(orchestrator.hook_mouse()));
            }
            return;
        }
        if live == self.before
            && revision == self.after
            && let Some(source) = latest.devices.get(&self.key)
            && let Some(device) = orchestrator.config.devices.get_mut(&self.key)
        {
            device.host_pointer.calibration = source.host_pointer.calibration;
            orchestrator.publish_hook_maps(orchestrator.hook_maps_for(orchestrator.hook_mouse()));
        } else {
            orchestrator.reload_config(latest);
        }
        orchestrator.observable.set_config_revision(revision);
    }
}

/// Save a mapped preset on its originating host mouse using the same
/// revision-checked edits as the other config writers. A disabled mouse, an
/// empty list, or a calibration that was turned off while queued does nothing.
pub fn save_preset(
    path: &Path,
    key: &str,
    preset: HostPreset,
) -> Result<Option<SavedHostPreset>, ConfigError> {
    let mut edit = ConfigEdit::load(path)?;
    let before = edit.revision();
    if !edit.config().device_enabled(key) {
        return Ok(None);
    }
    let Some(device) = edit.config_mut().devices.get_mut(key) else {
        return Ok(None);
    };
    let Some(calibration) = &mut device.host_pointer.calibration else {
        return Ok(None);
    };
    let presets = host_dpi_presets(&device.dpi_presets);
    let Some(index) = preset.index(&presets, *calibration) else {
        return Ok(None);
    };
    let next = presets[index];
    let changed = next != calibration.effective_dpi || calibration.preset_index != Some(index);
    calibration.effective_dpi = next;
    calibration.preset_index = Some(index);
    let after = if changed { edit.commit()? } else { before };
    Ok(Some(SavedHostPreset {
        key: key.to_owned(),
        before,
        after,
    }))
}
