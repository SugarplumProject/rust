//! The replies that hand out shared pages: one port descriptor per page, with the disposition of the
//! recorded replies, and nothing else (no NDR record and no status).

mod generated {
    include!(concat!(env!("OUT_DIR"), "/replies/generated.rs"));
}

pub use generated::*;
