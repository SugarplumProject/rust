//! Where the Dock is.

mod replies;
mod requests;

pub use crate::_generated::dock::*;
pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
