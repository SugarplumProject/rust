//! Which window an event is for, and which events a window gets.

mod replies;

pub use crate::_generated::events::requests::*;
pub use replies::*;

#[cfg(test)]
mod tests;
