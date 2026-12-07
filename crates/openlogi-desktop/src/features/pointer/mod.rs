//! Pointer sensitivity and wheel controls.

pub mod dpi;
mod glide_shape;
pub mod host;
pub mod momentum;
mod pointer_speed;
mod report_rate;
pub mod smartshift;

use gpui::{IntoElement, ParentElement, Rems, Styled, div, rems};

pub(crate) const POINTER_CARD_MIN_W: Rems = rems(20.75);

/// One wrapping column in a pointer settings grid.
pub(crate) fn pointer_grid_card(card: impl IntoElement) -> impl IntoElement {
    // At 100%, two cards plus one 16 px gap fit exactly inside the 720 px
    // window minimum after this tab's 20 px side insets, while still leaving a
    // usable slider: 332·2 + 16 + 20·2 = 720. In rems, the whole relationship
    // scales together.
    div()
        .min_w(POINTER_CARD_MIN_W)
        .flex_1()
        .h_full()
        .child(card)
}
