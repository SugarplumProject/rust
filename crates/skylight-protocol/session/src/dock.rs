//! Where the Dock is.

mod replies;
mod requests;

mod generated {
    include!(concat!(env!("OUT_DIR"), "/generated/DockFrame.rs"));
}

pub use generated::*;
pub use replies::*;
pub use requests::*;

#[cfg(test)]
mod tests;
