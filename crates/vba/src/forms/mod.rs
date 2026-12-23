// SPDX-License-Identifier: MIT OR Apache-2.0
//! UserForms: their design in the project's file and, while a macro runs, their controls.

mod constants;
mod design;
mod parts;
mod run;
mod state;

pub(crate) use constants::constant;
pub(crate) use design::read_forms;
pub use design::{Control, ControlKind, Design, Font};
pub(crate) use parts::{Part, Returned, What};
pub use run::{ControlView, FormAction, FormView};
pub(crate) use state::FormState;
pub use state::{Input, Shown};
