//! What the commands of `sugarplum` do: [`setup()`], [`update()`], [`rollback()`], [`doctor()`] and [`uninstall()`], and for developers
//! [`versions()`], [`switch()`] and [`remove_versions()`]. They run as the user, and say and ask everything through a [`Face`]. What needs root is done by other processes: unpacking Apple's files with few rights,
//! checking them, and running `install.sh`.
//!
//! For a setup, these processes take part, each of which is a hidden subcommand of `sugarplum`:
//!
//! 1. [`start()`] is what `sudo` runs. It takes the [`Request`] and the key from its input, writes them to `/run/sugarplum/setup`, starts
//!    `sugarplum-setup.service` and ends.
//! 2. [`run()`] is the service. It goes on when the user logs out. How far it is, it writes to a file that everybody can read
//!    ([`progress`]).
//! 3. [`unpack()`] reads the installer, as a user that owns nothing and in a sandbox, since the installer can be anything. The service
//!    trusts nothing that comes from it.
//! 4. [`clean_up()`] runs when the service ended, even if it was killed.
//!
//! For what needs no service, such as going back and removing Sugarplum, `sudo` runs [`change()`], which calls `install.sh` itself.
//!
//! The key goes through a pipe to the first, and is in one file between the first two, which only root can read. It gets into no argument,
//! log or error, and into no environment but the one that the user may have put it in.

#![forbid(unsafe_code)]

pub mod progress;

mod back;
mod computer;
mod direct;
mod doctor;
mod face;
mod follow;
mod front;
mod inspect;
mod installer;
mod machine;
mod service;
mod source;
mod start;
mod switch;
mod unpack;
mod versions;

#[cfg(test)]
mod testing;

pub use back::{rollback, uninstall};
pub use direct::{Change, change};
pub use doctor::doctor;
pub use face::{End, Face, Problem, Tone, Unfinished};
pub use front::{Development, Front, SetupOptions, setup, update};
pub use machine::{Machine, User};
pub use service::{clean_up, run};
pub use start::{Request, StartError, start};
pub use switch::{remove_versions, switch, versions};
pub use unpack::unpack;
pub use versions::{InvalidKey, InvalidName, VersionKey, VersionName};
