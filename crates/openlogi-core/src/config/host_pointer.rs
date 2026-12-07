//! Per-device pointer and wheel controls applied to Linux input events.

use nutype::nutype;
use serde::{Deserialize, Serialize};

use crate::binding::{Action, ButtonId};
use crate::hid::Dpi;

const SPEED_MIN: u16 = 25;
const SPEED_MAX: u16 = 300;
const PRECISION_MIN: u16 = 10;
const PRECISION_MAX: u16 = 90;

/// A multiplier for normal pointer movement or wheel distance, in percent.
#[nutype(
    const_fn,
    validate(greater_or_equal = SPEED_MIN, less_or_equal = SPEED_MAX),
    default = 100,
    derive(Debug, Clone, Copy, Default, PartialEq, Eq, TryFrom, Serialize, Deserialize)
)]
pub struct HostSpeed(u16);

impl HostSpeed {
    /// Range offered by the pointer and wheel speed controls.
    pub const RANGE: std::ops::RangeInclusive<u16> = SPEED_MIN..=SPEED_MAX;

    /// Distance out as a percentage of the incoming distance.
    #[must_use]
    pub const fn percent(self) -> u16 {
        self.into_inner()
    }
}

/// Pointer speed during a precision hold, as a percentage of normal speed.
#[nutype(
    const_fn,
    validate(greater_or_equal = PRECISION_MIN, less_or_equal = PRECISION_MAX),
    default = 50,
    derive(Debug, Clone, Copy, Default, PartialEq, Eq, TryFrom, Serialize, Deserialize)
)]
pub struct PrecisionSpeed(u16);

impl PrecisionSpeed {
    /// Range offered by the precision speed control.
    pub const RANGE: std::ops::RangeInclusive<u16> = PRECISION_MIN..=PRECISION_MAX;

    /// Percentage of the user's normal pointer speed while held.
    #[must_use]
    pub const fn percent(self) -> u16 {
        self.into_inner()
    }
}

/// The physical sensor level the owner selected with the EM11 NL's DPI button.
#[nutype(
    const_fn,
    validate(predicate = is_sensor_level),
    derive(Debug, Clone, Copy, PartialEq, Eq, TryFrom, Display, Serialize, Deserialize)
)]
pub struct HostSensorDpi(u16);

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "nutype predicates receive a reference to the wrapped value"
)]
const fn is_sensor_level(value: &u16) -> bool {
    matches!(value, 1000 | 1600 | 2400)
}

/// Effective counts per inch after host scaling. The physical sensor does not change.
#[nutype(
    const_fn,
    validate(predicate = is_effective_level),
    derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, TryFrom, Display, Serialize, Deserialize)
)]
pub struct HostEffectiveDpi(u16);

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "nutype predicates receive a reference to the wrapped value"
)]
const fn is_effective_level(value: &u16) -> bool {
    *value >= 400 && *value <= 4000 && value.is_multiple_of(100)
}

impl HostEffectiveDpi {
    /// Host-side slider bounds, in increments of 100 DPI.
    pub const RANGE: std::ops::RangeInclusive<u16> = 400..=4000;
}

/// The user-declared sensor level and the target movement on this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HostCalibration {
    /// Physical button setting, selected by the owner.
    pub sensor_dpi: HostSensorDpi,
    /// The movement the host driver should emit.
    pub effective_dpi: HostEffectiveDpi,
    /// Which saved preset is selected, including repeated values at distinct positions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_index: Option<usize>,
}

/// A saved software sensitivity preset selected by a mapped button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostPreset {
    /// Advance one preset, wrapping back to the first.
    Cycle,
    /// Advance one preset, stopping at the last.
    Next,
    /// Go back one preset, stopping at the first.
    Previous,
    /// Pick a zero-based preset, clamped to the saved list.
    Index(u8),
}

impl HostPreset {
    /// The four preset button actions shared with sensor-adjustable mice.
    #[must_use]
    pub const fn for_action(action: &Action) -> Option<Self> {
        match action {
            Action::CycleDpiPresets => Some(Self::Cycle),
            Action::NextDpiPreset => Some(Self::Next),
            Action::PreviousDpiPreset => Some(Self::Previous),
            Action::SetDpiPreset(index) => Some(Self::Index(*index)),
            _ => None,
        }
    }

    /// Select from the ordered levels shown in the host editor. Preserve the
    /// selected position even when two consecutive presets have the same DPI.
    #[must_use]
    pub fn index(
        self,
        presets: &[HostEffectiveDpi],
        calibration: HostCalibration,
    ) -> Option<usize> {
        let last = presets.len().checked_sub(1)?;
        let active = calibration
            .preset_index
            .filter(|&index| presets.get(index) == Some(&calibration.effective_dpi))
            .or_else(|| {
                presets
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, value)| {
                        value
                            .into_inner()
                            .abs_diff(calibration.effective_dpi.into_inner())
                    })
                    .map(|(index, _)| index)
            })?;
        Some(match self {
            Self::Cycle => (active + 1) % presets.len(),
            Self::Next => (active + 1).min(last),
            Self::Previous => active.saturating_sub(1),
            Self::Index(index) => usize::from(index).min(last),
        })
    }
}

/// Supported host sensitivity presets in their configured button order.
#[must_use]
pub fn host_dpi_presets(presets: &[Dpi]) -> Vec<HostEffectiveDpi> {
    presets
        .iter()
        .filter_map(|dpi| HostEffectiveDpi::try_from(dpi.into_inner()).ok())
        .collect()
}

/// A side button that may modify pointer motion or wheel events while held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HostThumbButton {
    /// Rear thumb button.
    Back,
    /// Front thumb button.
    Forward,
}

impl HostThumbButton {
    /// Physical binding that must still receive an ordinary tap.
    #[must_use]
    pub const fn button_id(self) -> ButtonId {
        match self {
            Self::Back => ButtonId::Back,
            Self::Forward => ButtonId::Forward,
        }
    }
}

/// Host-side controls for a single identified mouse. Defaults pass input
/// through at native speed and leave both thumb buttons available for bindings.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HostPointerSettings {
    /// Normal pointer movement multiplier.
    pub pointer_speed: HostSpeed,
    /// Optional calibration replacing the normal percentage while enabled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calibration: Option<HostCalibration>,
    /// Wheel distance multiplier.
    pub scroll_speed: HostSpeed,
    /// Relative pointer speed while the precision button is held.
    pub precision_speed: PrecisionSpeed,
    /// Reverse the wheel direction.
    pub reverse_scroll: bool,
    /// Holding this thumb button slows pointer motion.
    pub precision_button: Option<HostThumbButton>,
    /// Holding this thumb button turns vertical wheel motion sideways.
    pub horizontal_button: Option<HostThumbButton>,
}

impl HostPointerSettings {
    /// Change the declared physical level. Enabling calibration starts at the
    /// closest supported effective DPI to the current percentage. The saved
    /// percentage is restored unchanged when calibration is turned off.
    pub fn set_sensor_dpi(&mut self, sensor: Option<HostSensorDpi>) {
        self.calibration = sensor.and_then(|sensor_dpi| {
            if let Some(previous) = self.calibration {
                return Some(HostCalibration {
                    sensor_dpi,
                    ..previous
                });
            }
            // Physical levels are multiples of 100. Dividing first retains
            // the exact percentage while keeping the product within u16.
            let scaled = (sensor_dpi.into_inner() / 100) * self.pointer_speed.percent();
            let range = HostEffectiveDpi::RANGE;
            let rounded = ((scaled + 50) / 100 * 100).clamp(*range.start(), *range.end());
            Some(HostCalibration {
                sensor_dpi,
                effective_dpi: HostEffectiveDpi::try_from(rounded).ok()?,
                preset_index: None,
            })
        });
    }

    /// Exact signed-count gain numerator and denominator for an evdev motion.
    #[must_use]
    pub fn motion_ratio(self, precision: bool) -> (i64, i64) {
        let (output, input) = self.calibration.map_or_else(
            || (self.pointer_speed.percent(), 100),
            |calibration| {
                (
                    calibration.effective_dpi.into_inner(),
                    calibration.sensor_dpi.into_inner(),
                )
            },
        );
        let percent = if precision {
            self.precision_speed.percent()
        } else {
            100
        };
        (
            i64::from(output) * i64::from(percent),
            i64::from(input) * 100,
        )
    }

    /// Whether the device needs no saved override.
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

impl super::DeviceConfig {
    pub(super) fn is_protoarc(&self, key: &str) -> bool {
        self.identity
            .as_ref()
            .and_then(|identity| identity.driver_id.as_deref())
            .map_or_else(
                || {
                    key.starts_with("raw:25a7:faa0:0001:0002:")
                        && crate::device_order::PhysicalDeviceKey::parse(key).is_some()
                },
                |driver| driver == crate::hid::PROTOARC_EM11_NL_DRIVER_ID,
            )
    }

    /// Whether the global binding leaves this button available to host pointer modifiers.
    #[must_use]
    pub fn allows_host_pointer_hold(&self, button: ButtonId) -> bool {
        self.bindings
            .get(&button)
            .is_none_or(crate::binding::Binding::allows_host_pointer_hold)
    }

    /// Preserve an exclusive button action and drop the previous modifiers that conflict with it.
    pub(super) fn reconcile_host_button(&mut self, key: &str, button: ButtonId) {
        if !self.is_protoarc(key) || self.allows_host_pointer_hold(button) {
            return;
        }
        if self
            .host_pointer
            .precision_button
            .is_some_and(|thumb| thumb.button_id() == button)
        {
            self.host_pointer.precision_button = None;
        }
        if self
            .host_pointer
            .horizontal_button
            .is_some_and(|thumb| thumb.button_id() == button)
        {
            self.host_pointer.horizontal_button = None;
        }
        if let Some(binding @ crate::binding::Binding::WheelHold(_)) =
            self.bindings.get_mut(&button)
        {
            *binding = crate::binding::Binding::Single(binding.click_action());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_effective_presets_are_valid_and_preserve_button_order() {
        let list = host_dpi_presets(&[1600, 850, 400, 3000, 1600].map(Dpi::new));
        let current = HostCalibration {
            sensor_dpi: HostSensorDpi::try_from(1600).unwrap(),
            effective_dpi: HostEffectiveDpi::try_from(1600).unwrap(),
            preset_index: Some(3),
        };
        assert_eq!(
            list.iter().map(|dpi| dpi.into_inner()).collect::<Vec<_>>(),
            [1600, 400, 3000, 1600]
        );
        for (pick, expected) in [
            (HostPreset::Cycle, 0),
            (HostPreset::Next, 3),
            (HostPreset::Previous, 2),
            (HostPreset::Index(1), 1),
            (HostPreset::Index(9), 3),
        ] {
            assert_eq!(pick.index(&list, current), Some(expected));
            assert!(pick.index(&[], current).is_none());
        }
        let plain: HostPointerSettings = toml::from_str("pointer_speed = 185").unwrap();
        assert!(plain.calibration.is_none());
        assert!(!toml::to_string(&plain).unwrap().contains("calibration"));
        for invalid in [
            "sensor_dpi = 1599\neffective_dpi = 1600",
            "sensor_dpi = 1600\neffective_dpi = 1601",
        ] {
            toml::from_str::<HostPointerSettings>(&format!("[calibration]\n{invalid}"))
                .unwrap_err();
        }
    }

    #[test]
    fn calibration_declares_sensor_separately_from_software_gain() {
        let mut settings = HostPointerSettings {
            pointer_speed: HostSpeed::try_from(150).unwrap(),
            ..Default::default()
        };
        settings.set_sensor_dpi(Some(HostSensorDpi::try_from(1600).unwrap()));
        let calibration = settings.calibration.as_mut().unwrap();
        assert_eq!(calibration.effective_dpi.into_inner(), 2400);
        calibration.effective_dpi = HostEffectiveDpi::try_from(500).unwrap();
        let (gain, divisor) = settings.motion_ratio(false);
        assert_eq!(gain * 16, divisor * 5);
        let (gain, divisor) = settings.motion_ratio(true);
        assert_eq!(gain * 32, divisor * 5);
        settings.set_sensor_dpi(Some(HostSensorDpi::try_from(2400).unwrap()));
        assert_eq!(
            settings.calibration.unwrap().effective_dpi.into_inner(),
            500
        );
        settings.set_sensor_dpi(None);
        let (gain, divisor) = settings.motion_ratio(false);
        assert_eq!(gain * 2, divisor * 3);
        HostSensorDpi::try_from(1200).unwrap_err();
        for dpi in [399, 401, 3999, 4001] {
            HostEffectiveDpi::try_from(dpi).unwrap_err();
        }
    }
}
