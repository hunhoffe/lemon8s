//! Lemonnetes's tag rules: who may use a session, and which engines may serve it. A label is a set
//! of tags, and the empty label is public data.

#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::todo,
        clippy::unimplemented,
        clippy::dbg_macro,
        clippy::indexing_slicing
    )
)]

mod denial;
mod label;

pub use denial::Denial;
pub use label::{Compartment, Label};

/// Someone cleared for `clearance` may use a session at `label` only if it's within that.
pub fn within_clearance(label: &Label, clearance: &Label) -> Result<(), Denial> {
    if label.is_subset(clearance) {
        Ok(())
    } else {
        Err(Denial::LabelExceedsClearance {
            requested: label.clone(),
            clearance: clearance.clone(),
        })
    }
}

/// An engine labeled `engine` serves a session at `label` only if it's exactly that: each engine
/// serves one label, so data of different labels never shares one.
pub fn serves(label: &Label, engine: &Label) -> Result<(), Denial> {
    if label == engine {
        Ok(())
    } else {
        Err(Denial::DeploymentServesOtherLabel)
    }
}
