//! Per-device pointer and wheel controls applied to Linux input events.

use nutype::nutype;
use serde::{Deserialize, Serialize};

use crate::binding::ButtonId;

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
    /// Whether the device needs no saved override.
    pub(super) fn is_default(&self) -> bool {
        *self == Self::default()
    }
}
