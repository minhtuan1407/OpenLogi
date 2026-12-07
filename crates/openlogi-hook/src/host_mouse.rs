//! Effective button modes a physical host reader needs before forwarding an edge.

use std::collections::BTreeMap;
use std::sync::Arc;

use openlogi_core::binding::{Binding, ButtonId};
use openlogi_core::config::{HostPointerSettings, MomentumParams};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum ButtonMode {
    #[default]
    Tap,
    Immediate,
    Gesture,
    WheelHold,
}

/// Effective modes of the three remappable host buttons in this application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct HostMouseButtons([ButtonMode; 3]);

impl HostMouseButtons {
    const IDS: [ButtonId; 3] = [ButtonId::MiddleClick, ButtonId::Back, ButtonId::Forward];

    /// Determine which downs may be deferred for a tap or a physical wheel turn.
    #[must_use]
    pub fn from_bindings(bindings: &BTreeMap<ButtonId, Binding>) -> Self {
        Self(Self::IDS.map(|button| match bindings.get(&button) {
            Some(Binding::Gesture(_)) => ButtonMode::Gesture,
            Some(Binding::LongPress(_)) => ButtonMode::Immediate,
            Some(Binding::WheelHold(_)) => ButtonMode::WheelHold,
            Some(Binding::Single(action)) if action.requires_host_press_edges() => {
                ButtonMode::Immediate
            }
            _ => ButtonMode::Tap,
        }))
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn mode(self, id: ButtonId) -> ButtonMode {
        Self::IDS
            .iter()
            .position(|button| *button == id)
            .map_or(ButtonMode::Tap, |index| self.0[index])
    }
}

/// The input policy for one reader report. The settings allocation identifies
/// the published snapshot, including changes to its app-specific tap actions.
#[derive(Clone, Debug, PartialEq)]
pub struct HostMouseProfile {
    /// Explicitly enabled software wheel glide for this device.
    pub momentum: Option<MomentumParams>,
    /// Pointer and scroll transforms for the source device.
    pub pointing: Arc<HostPointerSettings>,
    /// Button ownership for the same snapshot.
    pub buttons: HostMouseButtons,
    /// Whether a button toggled precision on for this physical mouse.
    pub precision_latched: bool,
}

impl From<Arc<HostPointerSettings>> for HostMouseProfile {
    fn from(pointing: Arc<HostPointerSettings>) -> Self {
        Self {
            pointing,
            momentum: None,
            buttons: HostMouseButtons::default(),
            precision_latched: false,
        }
    }
}
