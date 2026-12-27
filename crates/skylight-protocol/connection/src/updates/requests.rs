//! The requests about holding back updates.

use sugarplum_models::UpdateSeed;
use sugarplum_skylight_protocol_base::request;

request! {
    /// `DisableUpdateForConnection` (29236): stop the connection's window updates from reaching the screen until
    /// [`ReenableUpdateForConnectionSync`].
    ///
    /// - **Reply:** none.
    /// - **Samples:** 279. The flag is 1 in all.
    ///
    /// Our server counts them, does not hold anything back yet, and does not act on the flag.
    #[derive(Copy)]
    DisableUpdateForConnection = 29236 -> () {
        /// Whether Apple's server also begins a transaction, if the connection has none open. It holds updates back either
        /// way.
        begin_transaction: bool,
    }
}

request! {
    /// `ReenableUpdateForConnectionSync` (29238): the counterpart of [`DisableUpdateForConnection`].
    ///
    /// - **Request:** complex: two port descriptors, both `MOVE_SEND`, which the relay turns into handles, then one word.
    /// - **Reply:** none. It is synchronous all the same, because the thread that sent it waits on the semaphore it
    ///   carries, for at most a second, so the server must have that signalled.
    /// - **Samples:** 279.
    #[derive(Copy, Eq)]
    ReenableUpdateForConnectionSync = 29238 -> ()
    ports {
        /// The first descriptor: the port `SLSReenableUpdateTokenCoalescing` was given, which Apple's server coalesces the
        /// connection's visual updates on. Null in all 72 decoded samples, and not acted on.
        coalescing_port: MoveSend,
        /// The second descriptor: a send right to a semaphore the client made, to signal once the update has been shown.
        /// Null if the client has none to wait on.
        semaphore: MoveSend,
    }
    body {
        /// The highest seed given to `SLSReenableUpdateTokenWithSeed` since the last call, 0 if none was.
        seed: UpdateSeed,
    }
}
