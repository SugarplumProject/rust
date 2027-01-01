//! LaunchServices' private calls that say which app is in front and what type an app has.
//!
//! The Mach relay makes them and must start whether or not the framework is there, so nothing links it: the library is
//! loaded by the first call, and CoreFoundation with it. The signatures match the Big Sur 20G1443 exports.

use std::ffi::{CStr, c_char, c_void};
use std::ptr::{NonNull, null, null_mut};
use std::sync::OnceLock;

use sugarplum_models::{AppType, ApplicationInformationSeed, ProcessSerialNumber, ReturnCode};

use crate::Unavailable;
use crate::late::{late_bound, late_constant, symbol};

/// The library, by its real path: Darling's dyld takes an image from the Big Sur cache only for the exact path it was told.
const LIBRARY: &CStr = c"/System/Library/Frameworks/CoreServices.framework/Versions/A/Frameworks/LaunchServices.framework/Versions/A/LaunchServices";

/// `kLSDefaultSessionID`. LaunchServices turns it into the caller's own session if that has graphics access, and leaves the
/// choice to the daemon if not (`NormalizeLSSessionID`, 0x7fff208289b7).
const DEFAULT_SESSION: i32 = -2;

/// `kLSNotifyApplicationTypeChanged`, from the table of names at 0x7fff20876798.
const APPLICATION_TYPE_CHANGED: u32 = 0x231;

late_bound! {
    set_front_application_long = c"_LSSetFrontApplicationLong":
        unsafe extern "C" fn(i32, u32, u32, *const c_void) -> i32;
    asn_create = c"_LSASNCreate":
        unsafe extern "C" fn(*const c_void, u32, u32) -> *const c_void;
    copy_application_information_item = c"_LSCopyApplicationInformationItem":
        unsafe extern "C" fn(i32, *const c_void, *const c_void) -> *const c_void;
    get_application_information_seed = c"_LSGetApplicationInformationSeed":
        unsafe extern "C" fn(i32, *const c_void) -> u32;
    set_application_information = c"_LSSetApplicationInformation":
        unsafe extern "C" fn(i32, *const c_void, *const c_void, *mut *const c_void) -> i32;
    schedule_notification = c"_LSScheduleNotificationOnQueueWithBlock":
        unsafe extern "C" fn(i32, *const c_void, *const c_void, *const Block) -> usize;
    modify_notification = c"_LSModifyNotification":
        unsafe extern "C" fn(
            usize, u32, *const u32, u32, *const u32, *const c_void, *const c_void,
        ) -> i32;
    dispatch_get_global_queue = c"dispatch_get_global_queue":
        unsafe extern "C" fn(isize, usize) -> *const c_void;
    cf_dictionary_create = c"CFDictionaryCreate": unsafe extern "C" fn(
        *const c_void, *const *const c_void, *const *const c_void, isize, *const c_void, *const c_void,
    ) -> *const c_void;
    cf_release = c"CFRelease": unsafe extern "C" fn(*const c_void);
    cf_equal = c"CFEqual": unsafe extern "C" fn(*const c_void, *const c_void) -> u8;
    cf_copy_description = c"CFCopyDescription":
        unsafe extern "C" fn(*const c_void) -> *const c_void;
    cf_string_get_c_string = c"CFStringGetCString":
        unsafe extern "C" fn(*const c_void, *mut c_char, isize, u32) -> u8;
}

late_constant! {
    application_type_key = c"_kLSApplicationTypeKey";
    foreground_type = c"_kLSApplicationForegroundTypeKey";
    ui_element_type = c"_kLSApplicationUIElementTypeKey";
    background_only_type = c"_kLSApplicationBackgroundOnlyTypeKey";
    type_to_restore_key = c"_kLSApplicationTypeToRestoreKey";
    null_object = c"kCFNull";
}

/// Why LaunchServices could not be called.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The library did not load. This is what dyld says about it.
    #[error("LaunchServices did not load: {0}")]
    NotLoaded(String),
    /// The library, which may be Darling's own, does not have the call.
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    /// The app has a type that is none of the three we know. This is how CoreFoundation describes it.
    #[error("LaunchServices gave an unknown application type: {0}")]
    UnknownType(String),
    /// CoreFoundation could not make the object that names an app.
    #[error("no memory for an application serial number")]
    NoMemory,
    /// LaunchServices refused the call with this status.
    #[error("LaunchServices refused it with status {}", .0.0)]
    Refused(ReturnCode),
    /// LaunchServices gave no notification to change.
    #[error("LaunchServices does not say when something changes")]
    NoNotification,
}

/// Tell LaunchServices that the app with this serial number is in front (`_LSSetFrontApplicationLong`, 0x7fff20987161), and
/// return its status. This is a synchronous request to `launchservicesd`, so it can block.
///
/// # Errors
///
/// If LaunchServices cannot be loaded or lacks the call.
pub fn set_front_application(psn: ProcessSerialNumber) -> Result<ReturnCode, Error> {
    load()?;
    let set = set_front_application_long()?;
    // SAFETY: the integers are passed by value, and a null options dictionary is allowed.
    let status = unsafe { set(DEFAULT_SESSION, psn.high, psn.low, null()) };
    Ok(ReturnCode(status))
}

/// The type of the app with this serial number, or `None` if LaunchServices has no such app. This can be a synchronous request to `launchservicesd`, so it can block.
///
/// # Errors
///
/// If LaunchServices cannot be loaded or lacks a call, or if the type is an unknown one.
pub fn application_type(psn: ProcessSerialNumber) -> Result<Option<AppType>, Error> {
    let asn = asn(psn)?;
    let Some(found) = information_item(&asn, application_type_key()?)? else {
        return Ok(None);
    };
    if found.equals(foreground_type()?)? {
        return Ok(Some(AppType::Regular));
    }
    if found.equals(ui_element_type()?)? {
        return Ok(Some(AppType::UiElement));
    }
    if found.equals(background_only_type()?)? {
        return Ok(Some(match type_to_restore(&asn)? {
            Some(_) => AppType::Dormant,
            None => AppType::BackgroundOnly,
        }));
    }
    Err(Error::UnknownType(found.description()?))
}

/// Give a [dormant](AppType::Dormant) app the type back that it had before, as SkyLight does for one that comes to the front
/// (`SetFrontProcessInternal`, 0x7fff24b348cf). Returns whether there was one to give back. This is a synchronous request to
/// `launchservicesd`, so it can block.
///
/// # Errors
///
/// If LaunchServices cannot be loaded, lacks a call or refuses the change.
pub fn restore_application_type(psn: ProcessSerialNumber) -> Result<bool, Error> {
    let asn = asn(psn)?;
    let Some(before) = type_to_restore(&asn)? else {
        return Ok(false);
    };
    let keys = [application_type_key()?, type_to_restore_key()?].map(<*mut c_void>::cast_const);
    // Null takes the key away.
    let values = [before.as_ptr(), null_object()?.cast_const()];
    let create = cf_dictionary_create()?;
    let for_keys = symbol(c"kCFTypeDictionaryKeyCallBacks")?;
    let for_values = symbol(c"kCFTypeDictionaryValueCallBacks")?;
    // SAFETY: both arrays have two live objects, and the callbacks are CoreFoundation's own for objects.
    let changes = unsafe {
        create(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            2,
            for_keys.as_ptr(),
            for_values.as_ptr(),
        )
    };
    let changes = Owned::new(changes)?.ok_or(Error::NoMemory)?;
    let set = set_application_information()?;
    // SAFETY: the serial number and the dictionary are live objects, and the last argument may be null.
    let status = unsafe { set(DEFAULT_SESSION, asn.as_ptr(), changes.as_ptr(), null_mut()) };
    match ReturnCode(status) {
        ReturnCode::SUCCESS => Ok(true),
        refused => Err(Error::Refused(refused)),
    }
}

/// Call `changed` whenever the type of any app changes, on a thread of the system's. It is not said which app it is. Only the
/// first call does something, because there is no way to stop it.
///
/// # Errors
///
/// If LaunchServices cannot be loaded, lacks a call or refuses to say.
pub fn watch_application_types(changed: Box<dyn Fn() + Send + Sync>) -> Result<(), Error> {
    load()?;
    let (schedule, modify) = (schedule_notification()?, modify_notification()?);
    let queue = dispatch_get_global_queue()?;
    let isa = symbol(c"_NSConcreteGlobalBlock")?;
    if CHANGED.set(changed).is_err() {
        return Ok(());
    }
    let block: &'static Block = Box::leak(Box::new(Block {
        isa: isa.as_ptr(),
        flags: Block::IS_GLOBAL,
        reserved: 0,
        invoke: type_changed,
        descriptor: &BLOCK_DESCRIPTOR,
    }));
    // SAFETY: 0 and 0 are the default priority and no flags.
    let queue = unsafe { queue(0, 0) };
    // SAFETY: null stands for every app, and the queue and the block live as long as the process.
    let notification = unsafe { schedule(DEFAULT_SESSION, null(), queue, block) };
    if notification == 0 {
        return Err(Error::NoNotification);
    }
    let added = [APPLICATION_TYPE_CHANGED];
    // SAFETY: the one code to add is there for the call, none is taken away, and the last two arguments may be null.
    let status = unsafe { modify(notification, 1, added.as_ptr(), 0, null(), null(), null()) };
    match ReturnCode(status) {
        ReturnCode::SUCCESS => Ok(()),
        refused => Err(Error::Refused(refused)),
    }
}

/// What [`watch_application_types`] calls.
static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// A block that captures nothing, as the compiler lays one out.
#[repr(C)]
struct Block {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    /// LaunchServices passes six more arguments, such as the code and the app. None is used.
    invoke: extern "C" fn(*const Self),
    descriptor: &'static BlockDescriptor,
}

impl Block {
    /// `BLOCK_IS_GLOBAL`: it is never copied or freed.
    const IS_GLOBAL: i32 = 1 << 28;
}

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

static BLOCK_DESCRIPTOR: BlockDescriptor = BlockDescriptor {
    reserved: 0,
    size: size_of::<Block>(),
};

extern "C" fn type_changed(_: *const Block) {
    if let Some(changed) = CHANGED.get() {
        changed();
    }
}

/// The type that an app gets back when it comes to the front, if it has one.
fn type_to_restore(asn: &Owned) -> Result<Option<Owned>, Error> {
    information_item(asn, type_to_restore_key()?)
}

/// One of the things that LaunchServices knows of an app (`_LSCopyApplicationInformationItem`, 0x7fff20830af9), if it has it.
fn information_item(asn: &Owned, key: *mut c_void) -> Result<Option<Owned>, Error> {
    let copy = copy_application_information_item()?;
    // SAFETY: the serial number and the key are live objects for the call.
    Owned::new(unsafe { copy(DEFAULT_SESSION, asn.as_ptr(), key) })
}

/// The number that changes whenever something changes that LaunchServices knows of the app with this serial number
/// (`_LSGetApplicationInformationSeed`, 0x7fff2098c504), or `None` if it has none for it. SkyLight keeps an app's type until
/// this changes (`_compareApplicationType`, 0x7fff24bf4ed8), and asks for the type each time if there is no number.
///
/// # Errors
///
/// If LaunchServices cannot be loaded or lacks a call.
pub fn application_information_seed(
    psn: ProcessSerialNumber,
) -> Result<Option<ApplicationInformationSeed>, Error> {
    let asn = asn(psn)?;
    let get = get_application_information_seed()?;
    // SAFETY: the serial number is a live object for the call.
    let seed = unsafe { get(DEFAULT_SESSION, asn.as_ptr()) };
    Ok((seed != 0).then_some(ApplicationInformationSeed(seed)))
}

/// A CoreFoundation object that this module got with a reference of its own, which goes when this does.
struct Owned {
    object: NonNull<c_void>,
    release: unsafe extern "C" fn(*const c_void),
}

impl Owned {
    /// Take over the reference that a call returned. `None` for null.
    fn new(object: *const c_void) -> Result<Option<Self>, Error> {
        let release = cf_release()?;
        Ok(NonNull::new(object.cast_mut()).map(|object| Self { object, release }))
    }

    const fn as_ptr(&self) -> *const c_void {
        self.object.as_ptr()
    }

    /// Whether this object equals `other`, one of the constants of LaunchServices.
    fn equals(&self, other: *const c_void) -> Result<bool, Error> {
        let equal = cf_equal()?;
        // SAFETY: this object is live, and a constant lives as long as the process.
        Ok(unsafe { equal(self.as_ptr(), other) } != 0)
    }

    /// What CoreFoundation says about the object, for the log.
    fn description(&self) -> Result<String, Error> {
        /// `kCFStringEncodingUTF8`.
        const UTF_8: u32 = 0x0800_0100;
        let (describe, get) = (cf_copy_description()?, cf_string_get_c_string()?);
        // SAFETY: this object is live.
        let text = unsafe { describe(self.as_ptr()) };
        let Some(text) = Self::new(text)? else {
            return Ok("no description".to_owned());
        };
        let mut bytes = [0_u8; 512];
        // SAFETY: the text is a live CFString, and the length is that of the buffer.
        let fits = unsafe { get(text.as_ptr(), bytes.as_mut_ptr().cast(), 512, UTF_8) } != 0;
        Ok(match CStr::from_bytes_until_nul(&bytes) {
            Ok(text) if fits => text.to_string_lossy().into_owned(),
            _ => "a long description".to_owned(),
        })
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this owns one reference to the object, and nothing uses that after this.
        unsafe { (self.release)(self.as_ptr()) }
    }
}

/// The object that LaunchServices names an app by (`_LSASNCreate`, 0x7fff2082cb66).
fn asn(psn: ProcessSerialNumber) -> Result<Owned, Error> {
    load()?;
    let create = asn_create()?;
    // SAFETY: a null allocator stands for the default one, and the integers are passed by value.
    let asn = unsafe { create(null(), psn.high, psn.low) };
    Owned::new(asn)?.ok_or(Error::NoMemory)
}

/// Load the library, or find it loaded.
fn load() -> Result<(), Error> {
    // SAFETY: the path is NUL-terminated, and the library is a system framework whose initializers any process may run.
    let handle = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_LAZY | libc::RTLD_GLOBAL) };
    if !handle.is_null() {
        return Ok(());
    }
    // SAFETY: takes no arguments.
    let reason = unsafe { libc::dlerror() };
    if reason.is_null() {
        return Err(Error::NotLoaded("no reason given".to_owned()));
    }
    // SAFETY: a non-null result is a NUL-terminated string, which lives until this thread's next dl call.
    let reason = unsafe { CStr::from_ptr(reason) };
    Err(Error::NotLoaded(reason.to_string_lossy().into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The call is found but not made: it would change the front app of the Mac that runs the test.
    #[test]
    fn the_call_is_found_once_the_library_is_loaded() {
        load().unwrap();
        assert!(set_front_application_long().is_ok());
    }

    /// No app has this serial number, so the answer is the same on every Mac.
    #[test]
    fn an_app_that_is_not_there_has_no_type_and_no_seed() {
        let nobody = ProcessSerialNumber {
            high: 0,
            low: 0x7fff_fff0,
        };
        assert_eq!(application_type(nobody).unwrap(), None);
        assert_eq!(application_information_seed(nobody).unwrap(), None);
        assert!(!restore_application_type(nobody).unwrap());
    }

    #[test]
    fn launch_services_takes_the_block_that_hears_of_changed_types() {
        watch_application_types(Box::new(|| {})).unwrap();
        // The second time nothing is asked of it.
        watch_application_types(Box::new(|| unreachable!())).unwrap();
    }

    #[test]
    fn a_type_equals_only_its_own_constant_and_an_unknown_one_is_described() {
        late_bound! {
            retain = c"CFRetain": unsafe extern "C" fn(*const c_void) -> *const c_void;
        }
        load().unwrap();
        let constants =
            [foreground_type(), ui_element_type(), background_only_type()].map(Result::unwrap);
        let held = constants.map(|constant| {
            // SAFETY: the constant is a live object.
            let object = unsafe { retain().unwrap()(constant) };
            Owned::new(object).unwrap().unwrap()
        });
        for (at, object) in held.iter().enumerate() {
            for (other, constant) in constants.into_iter().enumerate() {
                assert_eq!(object.equals(constant).unwrap(), at == other);
            }
        }
        let described = held[1].description().unwrap();
        assert!(described.contains("UIElement"), "{described}");
    }
}
