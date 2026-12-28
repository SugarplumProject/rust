//! The requests about event taps.

mod generated {
    include!(concat!(
        env!("OUT_DIR"),
        "/event_taps/requests/generated.rs"
    ));
}

pub use generated::*;
