//! Apple's connection-level routines (event coalescing, update batching, hot keys, connection properties, cursors,
//! show and hide requests, color spaces), answered from or stored in the server's state.

mod color_spaces;
mod cursors;
mod events;
mod helpers;
mod hot_keys;
mod key_focus;
mod properties;
mod show_hide;
mod structural_regions;
mod updates;

use sugarplum_skylight_protocol::connection::{ConnectionCall, ConnectionReply};

use crate::Backings;
use crate::skylight::handler::{Cx, dispatch};
use crate::skylight::refusal::Refusal;

pub(super) fn connection_call<B: Backings>(
    call: ConnectionCall,
    cx: &mut Cx<'_, B>,
) -> Result<ConnectionReply, Refusal> {
    dispatch!(call, cx, ConnectionCall => ConnectionReply {
        // These need no connection of the sender's, so their handlers do not ask for one with [`Cx::app`]. Most are served on
        // the session port, which a process also uses on a socket that has no connection yet.
        CopyColorSpace,
        RegisterColorSpace,
        SetSymbolicHotKeyEnabled,
        IsSymbolicHotKeyEnabled,
        ShowCursor,
        ObscureCursor,
        GetSymbolicHotKeyRepresentation,
        GetSymbolicHotKeyValue,
        GetSymbolicHotKeyValuesAndStates,
        // The handlers of all the others begin with [`Cx::app`].
        DisableUpdateForConnection,
        ReenableUpdateForConnectionSync,
        SetSymbolicHotKeyWithOption,
        SetHotKey,
        RemoveHotKey,
        ForceWaitCursorActive,
        SetPressureConfigurationOverride,
        CompleteServiceReq,
        AppShowHideOp,
        GetKeyFocusProcess,
        StealKeyFocusReturningID,
        ReleaseKeyFocusWithID,
        DequeueHideOrShowServiceReq,
        IsCursorRegistered,
        RegisterCursorImages,
        GetConnectionProperty,
        GetPortStreamOutofline,
        ReserveStructuralRegionIDRange,
        AddStructuralRegionOfType,
        RemoveStructuralRegion,
        TrackingRegionSetForceConfig,
        SetKeyTranslationTable,
        SetBackgroundEventMaskAndShape,
        SetConnectionProperty,
        SetAuxConn,
        RegisterForKey,
        ExitSpecialKeyMode,
        SetEventCapture,
        GetCursorScale,
        CoalesceEventsInMask,
        ConnectionSetSpinning,
        SetRegisteredCursor,
        SetGlobalHotKeyOperatingMode,
        StructuralRegionSetEventMask,
        StructuralRegionSetClippedByWindow,
        StructuralRegionSetShape,
        TrackingRegionSetIsEnabled,
    })
}

#[cfg(test)]
mod tests {
    use sugarplum_models::{ConnectionId, HotKeyId, Pid};
    use sugarplum_skylight_protocol::connection::{
        ConnectionSetSpinning, GetCursorScale, IsSymbolicHotKeyEnabled,
    };
    use sugarplum_skylight_protocol::message::MigError;
    use sugarplum_skylight_protocol::routine::RequestMessage;
    use sugarplum_skylight_protocol::window::GetOnScreenWindowCount;

    use crate::WindowServer;
    use crate::skylight::request::tests::{
        NoPixels, ask, code, new_socket, retcode, sender, server,
    };

    #[test]
    fn a_sender_without_a_connection_is_refused_all_but_the_routines_that_need_none() {
        fn status<R: RequestMessage>(
            server: &mut WindowServer<NoPixels>,
            client: ConnectionId,
            request: &R,
        ) -> i32 {
            retcode(&ask(server, client, sender(700, 1), request))
        }
        let mut server = server();
        let client = new_socket(&mut server);
        // Its process is known, which the check before the handlers asks for.
        assert!(server.register(client, Pid(700)));
        let refused = code(MigError::BadArguments);
        let stored = ConnectionSetSpinning { spinning: true };
        assert_eq!(status(&mut server, client, &stored), refused);
        // Nothing of the connection is in this answer.
        assert_eq!(status(&mut server, client, &GetCursorScale), refused);

        let cid = ConnectionId(0);
        let count = GetOnScreenWindowCount { connection: cid };
        assert_eq!(status(&mut server, client, &count), 0);
        let hot_key = HotKeyId(0xa4);
        let enabled = IsSymbolicHotKeyEnabled { hot_key };
        assert_eq!(status(&mut server, client, &enabled), 0);
    }
}
