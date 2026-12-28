//! The requests about Spaces and managed displays, and the enum that decodes them.

mod generated {
    include!(concat!(env!("OUT_DIR"), "/requests/generated.rs"));
}
mod impls;

use sugarplum_skylight_protocol_base::calls;

pub use generated::*;

calls! {
    /// A decoded routine about Spaces.
    SpaceCall -> SpaceReply {
        Name(SpaceCopyName),
        Type(SpaceGetType),
        ManagedShape(SpaceCopyManagedShape),
        Current(ManagedDisplayGetCurrentSpace),
        AllowsWindow(ManagedDisplayCurrentSpaceAllowsWindow),
        RoleWindow(ManagedDisplaySetRoleWindow),
        Windows(CopyWindowsWithOptionsAndTags),
        Create(SpaceCreate),
        Destroy(SpaceDestroy),
        Show(ShowSpaces),
        AddWindows(AddWindowsToSpaces),
        ManagedDisplays(CopyManagedDisplaySpaces),
        Preferences(SetPreferencesForWorkspaces),
        ReassociateWindows(ReassociateWindowsSpacesByGeometry),
        NotificationConnection(SetNotificationConnectionForWorkspaces),
        Spaces(CopySpaces),
        SpacesForWindows(CopySpacesForWindows),
        EnsureSpace(EnsureSpaceSwitchToActiveProcess),
        ManagementMode(GetSpaceManagementMode),
    }
}
