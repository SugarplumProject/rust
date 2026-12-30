//! Apple's CoreAnimation render server, which QuartzCore has, and its renderer for the CPU.
//!
//! An app's `CAContext` commits its layers to the render server, `com.apple.CARenderServer`. WindowServer hosts that server on a
//! Mac. This starts it in the calling process, says when a context was committed, and draws a context into memory the way
//! SkyLight does for a window without the GPU (`_CGLayerKitFetch`), one over the other if there are several.
//!
//! None of the calls is in the SDK. The signatures match the Big Sur 20G1443 exports, and `harness/probes/render_server_probe.m`
//! in the sugarplum repository tests them. QuartzCore is loaded by the first call, so nothing here links it.

use std::ffi::{CStr, c_char, c_int, c_long, c_ulong, c_void};
use std::ptr::{NonNull, null, null_mut};
use std::sync::OnceLock;
use std::time::Duration;

use objc2_core_foundation::CGRect;
use sugarplum_models::display::BYTES_PER_PIXEL;
use sugarplum_models::{LayerContextId, PixelBox, PixelScale, PixelSize, RowBytes, Rows};

use crate::Unavailable;
use crate::late::{late_constant, symbol};
use crate::shm::Pixels;

/// The library, by its real path: Darling's dyld takes an image from the Big Sur cache only for the exact path it was told.
const LIBRARY: &CStr = c"/System/Library/Frameworks/QuartzCore.framework/Versions/A/QuartzCore";

/// The number of the notification that a context was committed (`CA::Render::Context::did_commit`, 0x7fff26f1869c, posts it).
const DID_COMMIT: c_int = 5;

/// What SkyLight tells the renderer. What 0x80 stands for is not known. Bit 0 is not set, with which the first row of the
/// memory would be y = 0: layers have y going up, so without it the picture has its top in the first row.
const FEATURES: u32 = 0x80;

/// The size of the memory for an update. SkyLight gives it 0x1fe4 bytes.
const UPDATE_BYTES: usize = 0x2000;

/// `CGRect *` parameters are only read.
type Rect = *const CGRect;
/// What QuartzCore calls for a notification, with the object it is about, the argument of the observer and a dictionary.
type Observer = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);

/// Declare QuartzCore's functions, and how to find them all.
macro_rules! functions {
    ($($(#[$doc:meta])* $name:ident = $symbol:literal: $ty:ty;)*) => {
        /// QuartzCore's functions.
        struct Functions {
            $($(#[$doc])* $name: $ty,)*
        }

        impl Functions {
            /// All of them, if the library that has them is loaded. Only then are they kept.
            fn find() -> Result<&'static Self, Unavailable> {
                static CACHE: OnceLock<Functions> = OnceLock::new();
                if let Some(functions) = CACHE.get() {
                    return Ok(functions);
                }
                let functions = Self {
                    $($name: {
                        let address = symbol($symbol)?;
                        // SAFETY: the declaration gives the signature of this export.
                        unsafe { std::mem::transmute::<*mut c_void, $ty>(address.as_ptr()) }
                    },)*
                };
                Ok(CACHE.get_or_init(|| functions))
            }
        }
    };
}

functions! {
    /// Check in with launchd as the server of this name, or of `com.apple.CARenderServer` if it is null. Returns a `bool`.
    register = c"CARenderServerRegister": unsafe extern "C" fn(*const c_char) -> u8;
    /// Start the server's thread. Returns a `bool`.
    start = c"CARenderServerStart": unsafe extern "C" fn() -> u8;
    /// Call a function on each notification of this number, about any object if the second argument is null.
    add_observer = c"CARenderNotificationAddObserver":
        unsafe extern "C" fn(c_int, *mut c_void, Observer, *mut c_void);
    /// A reference to the context with this id, which the caller releases, or null.
    context_by_id = c"CARenderContextById": unsafe extern "C" fn(u32) -> *mut c_void;
    context_id = c"CARenderContextGetId": unsafe extern "C" fn(*mut c_void) -> u32;
    context_lock = c"CARenderContextLock": unsafe extern "C" fn(*mut c_void);
    context_unlock = c"CARenderContextUnlock": unsafe extern "C" fn(*mut c_void);
    release = c"CARenderRelease": unsafe extern "C" fn(*mut c_void);
    /// A renderer with these callbacks, which say whether it draws with the CPU, their argument, and flags.
    renderer_new = c"CARenderOGLNew":
        unsafe extern "C" fn(*const c_void, *mut c_void, u32) -> *mut c_void;
    /// The part of the destination to draw, in pixels, with y going up. Nothing outside it is written.
    renderer_set_update_rect = c"CARenderOGLSetUpdateRect": unsafe extern "C" fn(*mut c_void, Rect);
    /// Pixels per point.
    renderer_set_scale = c"CARenderOGLSetScale": unsafe extern "C" fn(*mut c_void, f64);
    renderer_set_features = c"CARenderOGLSetFeatureFlags": unsafe extern "C" fn(*mut c_void, u32);
    /// The memory to draw into: the pixels, their bytes per row and bits per pixel, a mask with its bytes per row, and the
    /// place and size in pixels. Returns a `bool`.
    renderer_set_destination = c"CARenderSoftwareSetDestination": unsafe extern "C" fn(
        *mut c_void, *mut c_void, c_long, c_ulong, *mut c_void, c_long, c_int, c_int, c_int, c_int,
    ) -> u8;
    renderer_render = c"CARenderOGLRender": unsafe extern "C" fn(*mut c_void, *mut c_void);
    /// The number of a new update.
    update_seed = c"CARenderUpdateAllocateSeed": unsafe extern "C" fn() -> u32;
    /// An update in this memory of so many bytes, for a time, a time stamp of a display or null, a number and the bounds in
    /// points. Null if it could not be made.
    update_begin = c"CARenderUpdateBegin":
        unsafe extern "C" fn(*mut c_void, usize, f64, *const c_void, u32, Rect) -> *mut c_void;
    update_add_context = c"CARenderUpdateAddContext": unsafe extern "C" fn(*mut c_void, *mut c_void);
    /// A part to draw, in points.
    update_add_rect = c"CARenderUpdateAddRect": unsafe extern "C" fn(*mut c_void, Rect);
    /// When the update has to be drawn again because something in it moves. Infinity if never.
    update_next_time = c"CARenderUpdateGetNextTime": unsafe extern "C" fn(*mut c_void) -> f64;
    update_finish = c"CARenderUpdateFinish": unsafe extern "C" fn(*mut c_void);
    /// The clock of the times above.
    media_time = c"CACurrentMediaTime": unsafe extern "C" fn() -> f64;
}

late_constant! {
    software_callbacks = c"kCARenderSoftwareCallbacksRef";
}

/// Why the server or its renderer does not work.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The library did not load. This is what dyld says about it.
    #[error("QuartzCore did not load: {0}")]
    NotLoaded(String),
    /// The library, which may be Darling's own, does not have a call.
    #[error(transparent)]
    Unavailable(#[from] Unavailable),
    /// `CARenderServerRegister` failed: launchd does not have the service for this process, or another one has it.
    #[error("the service of the render server could not be registered")]
    NotRegistered,
    /// `CARenderServerStart` failed.
    #[error("the render server could not be started")]
    NotStarted,
    /// `CARenderOGLNew` failed.
    #[error("QuartzCore made no renderer")]
    NoRenderer,
    /// `CARenderUpdateBegin` failed.
    #[error("QuartzCore made no update")]
    NoUpdate,
    /// `CARenderSoftwareSetDestination` failed.
    #[error("the renderer does not take the memory to draw into")]
    Destination,
}

/// Apple's render server, running in this process.
pub struct RenderServer {
    functions: &'static Functions,
}

impl RenderServer {
    /// Register `com.apple.CARenderServer`, which the launchd job of this process has to declare, and start the server. It
    /// runs until the process ends.
    ///
    /// `on_commit` is called with each context that an app committed, on the server's own thread. It has to return at once.
    ///
    /// # Errors
    ///
    /// If QuartzCore cannot be loaded or lacks a call, or if the server cannot be registered or started.
    pub fn start<F: Fn(LayerContextId) + Send + Sync + 'static>(
        on_commit: F,
    ) -> Result<Self, Error> {
        /// What the observer calls.
        struct Watcher<F> {
            functions: &'static Functions,
            on_commit: F,
        }

        /// The observer, whose argument is a [`Watcher`].
        unsafe extern "C" fn committed<F: Fn(LayerContextId)>(
            context: *mut c_void,
            watcher: *mut c_void,
            _: *mut c_void,
        ) {
            // SAFETY: the argument is what `start` gave with this function: a watcher that is never freed or changed.
            let watcher = unsafe { &*watcher.cast::<Watcher<F>>() };
            // SAFETY: the notification is about a context, which lives while its observers are called.
            let id = unsafe { (watcher.functions.context_id)(context) };
            (watcher.on_commit)(LayerContextId(id));
        }

        load()?;
        let functions = Functions::find()?;
        // SAFETY: a null name stands for `com.apple.CARenderServer`.
        if unsafe { (functions.register)(null()) } == 0 {
            return Err(Error::NotRegistered);
        }
        // Never freed, because the observer is never removed. It can be called from any thread, and `F` allows that.
        let watcher: *mut Watcher<F> = Box::leak(Box::new(Watcher {
            functions,
            on_commit,
        }));
        // SAFETY: a null object stands for every context. The function has the observer's signature, and its argument lives as
        // long as the process.
        unsafe {
            (functions.add_observer)(DID_COMMIT, null_mut(), committed::<F>, watcher.cast());
        }
        // SAFETY: takes no arguments.
        if unsafe { (functions.start)() } == 0 {
            return Err(Error::NotStarted);
        }
        Ok(Self { functions })
    }

    /// The context with this id, or `None` if no app has committed it, or its app is gone.
    #[must_use]
    pub fn context(&self, id: LayerContextId) -> Option<RenderContext> {
        // SAFETY: the id is passed by value.
        let object = unsafe { (self.functions.context_by_id)(id.0) };
        Some(RenderContext {
            functions: self.functions,
            object: NonNull::new(object)?,
        })
    }

    /// A renderer that draws with the CPU.
    ///
    /// # Errors
    ///
    /// If QuartzCore makes none.
    pub fn renderer(&self) -> Result<Renderer, Error> {
        let callbacks = software_callbacks()?;
        // SAFETY: the callbacks are QuartzCore's own, and take no argument.
        let object = unsafe { (self.functions.renderer_new)(callbacks, null_mut(), 0) };
        Ok(Renderer {
            functions: self.functions,
            object: NonNull::new(object).ok_or(Error::NoRenderer)?,
            memory: Box::new(UpdateMemory([0; UPDATE_BYTES])),
        })
    }
}

/// Load the library, or find it loaded.
fn load() -> Result<(), Error> {
    // SAFETY: the path is NUL-terminated, and the library is a system framework whose initializers any process may run.
    let handle = unsafe { libc::dlopen(LIBRARY.as_ptr(), libc::RTLD_NOW | libc::RTLD_GLOBAL) };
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

/// The layers of an app's context, as it last committed them. The server keeps them at least as long as this lives.
pub struct RenderContext {
    functions: &'static Functions,
    object: NonNull<c_void>,
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        // SAFETY: this owns the one reference that `CARenderContextById` returned.
        unsafe { (self.functions.release)(self.object.as_ptr()) };
    }
}

/// The memory that an update is made in.
#[repr(C, align(16))]
struct UpdateMemory([u8; UPDATE_BYTES]);

/// QuartzCore's renderer for the CPU. It stays where it was made, and is never freed.
pub struct Renderer {
    functions: &'static Functions,
    object: NonNull<c_void>,
    memory: Box<UpdateMemory>,
}

/// A drawing under way, in the renderer's memory.
struct Update<'a> {
    functions: &'static Functions,
    object: NonNull<c_void>,
    _memory: &'a mut UpdateMemory,
}

impl Drop for Update<'_> {
    fn drop(&mut self) {
        // SAFETY: this is the one update that `CARenderUpdateBegin` made here, and nothing uses it after this.
        unsafe { (self.functions.update_finish)(self.object.as_ptr()) };
    }
}

impl Renderer {
    /// Draw a context over what is in `pixels`, which has `size` pixels in packed rows, `scale` of them for each point. The first
    /// row is the top of the picture, and the origin of the context is its bottom left. Only the pixels in `area` change.
    ///
    /// Returns how long after the start of the drawing it has to be drawn again, because of an animation. `None` if nothing in
    /// it moves.
    ///
    /// # Errors
    ///
    /// If QuartzCore does not take one of the arguments.
    ///
    /// # Panics
    ///
    /// If `pixels` does not have that many.
    pub fn draw(
        &mut self,
        context: &RenderContext,
        pixels: &Pixels,
        size: PixelSize,
        scale: PixelScale,
        area: PixelBox,
    ) -> Result<Option<Duration>, Error> {
        let stride = RowBytes::packed(size.width);
        assert!(
            Rows::all(size).bytes(stride).end <= pixels.len(),
            "no room for {size:?} pixels"
        );
        let functions = self.functions;
        let renderer = self.object.as_ptr();
        // SAFETY: takes no arguments.
        let start = unsafe { (functions.media_time)() };
        // SAFETY: takes no arguments.
        let seed = unsafe { (functions.update_seed)() };
        // Layers have y going up from the bottom.
        let bottom = f64::from(size.height) - f64::from(area.max.y);
        let in_pixels = rect((f64::from(area.min.x), bottom), area.size().to_f64());
        let in_points = rect((0.0, 0.0), size.to_f64() / scale);
        let memory = &mut *self.memory;
        // SAFETY: the memory is as large as said and this borrows it until the update is finished. The bounds are only read, and
        // a null time stamp stands for no display.
        let update = unsafe {
            (functions.update_begin)(
                memory.0.as_mut_ptr().cast(),
                UPDATE_BYTES,
                start,
                null(),
                seed,
                &raw const in_points,
            )
        };
        let update = Update {
            functions,
            object: NonNull::new(update).ok_or(Error::NoUpdate)?,
            _memory: memory,
        };
        let object = update.object.as_ptr();
        let layers = context.object.as_ptr();
        // SAFETY: `context` holds a reference to it. The server's thread may be about to change it.
        unsafe { (functions.context_lock)(layers) };
        // SAFETY: both are alive, and the context is locked. The update keeps what it needs of the context.
        unsafe { (functions.update_add_context)(object, layers) };
        // SAFETY: this thread has just locked it.
        unsafe { (functions.context_unlock)(layers) };
        // SAFETY: the update is alive, and the rectangle is only read.
        unsafe { (functions.update_add_rect)(object, &raw const in_points) };
        // SAFETY: the renderer is alive, and the rectangle is only read.
        unsafe { (functions.renderer_set_update_rect)(renderer, &raw const in_pixels) };
        // SAFETY: the renderer is alive, and the number is passed by value.
        unsafe { (functions.renderer_set_scale)(renderer, scale.get()) };
        // SAFETY: as above.
        unsafe { (functions.renderer_set_features)(renderer, FEATURES) };
        // SAFETY: the memory has all the rows, as checked at the start, and no mask stands for none. The renderer writes there
        // only in `render`, below: the next drawing gives it other memory first.
        let taken = unsafe {
            (functions.renderer_set_destination)(
                renderer,
                pixels.address().cast(),
                stride.bytes() as c_long,
                8 * BYTES_PER_PIXEL as c_ulong,
                null_mut(),
                0,
                0,
                0,
                size.width.cast_signed(),
                size.height.cast_signed(),
            )
        };
        if taken == 0 {
            return Err(Error::Destination);
        }
        // SAFETY: both are alive, and the caller does nothing else with the pixels meanwhile (see `Pixels`).
        unsafe { (functions.renderer_render)(renderer, object) };
        // SAFETY: the update is alive.
        let next = unsafe { (functions.update_next_time)(object) };
        Ok(wait(start, next))
    }
}

/// A rectangle of this size, whose lowest corner is at `(x, y)`.
const fn rect<U>((x, y): (f64, f64), size: euclid::Size2D<f64, U>) -> CGRect {
    CGRect {
        origin: objc2_core_foundation::CGPoint { x, y },
        size: objc2_core_foundation::CGSize {
            width: size.width,
            height: size.height,
        },
    }
}

/// How long it is from `start` to `next`. `None` if that never comes, or is no time at all.
fn wait(start: f64, next: f64) -> Option<Duration> {
    if next < start {
        return Some(Duration::ZERO);
    }
    Duration::try_from_secs_f64(next - start).ok()
}

#[cfg(test)]
mod tests {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_core_graphics::CGColor;

    use super::*;
    use crate::darwin::autorelease_pool;

    /// The server is not started: the Mac that runs the test has one.
    #[test]
    fn every_call_is_found_once_the_library_is_loaded() {
        load().unwrap();
        assert!(Functions::find().is_ok());
        assert!(software_callbacks().is_ok());
    }

    /// A context with the layers of this process, as an app has them.
    struct Drawn(Retained<AnyObject>);

    impl Drawn {
        /// One layer of this gray, whose corner is at `origin` and which has equal sides, in points.
        fn square(origin: (f64, f64), side: f64, gray: f64) -> Self {
            let class = |name| AnyClass::get(name).unwrap();
            // SAFETY: each of these returns an object, which is retained.
            let context: Retained<AnyObject> =
                unsafe { msg_send![class(c"CAContext"), localContext] };
            // SAFETY: as above.
            let root: Retained<AnyObject> = unsafe { msg_send![class(c"CALayer"), layer] };
            // SAFETY: as above.
            let layer: Retained<AnyObject> = unsafe { msg_send![class(c"CALayer"), layer] };
            let frame = rect(origin, euclid::Size2D::<_, ()>::new(side, side));
            let color = CGColor::new_generic_gray(gray, 1.0);
            // SAFETY: a `CALayer` takes a `CGRect`.
            let () = unsafe { msg_send![&layer, setFrame: frame] };
            // SAFETY: a `CALayer` takes a `CGColor`.
            let () = unsafe { msg_send![&layer, setBackgroundColor: &*color] };
            // SAFETY: a `CALayer` takes a `CALayer`.
            let () = unsafe { msg_send![&root, addSublayer: &*layer] };
            // SAFETY: a `CAContext` takes a `CALayer`.
            let () = unsafe { msg_send![&context, setLayer: &*root] };
            // SAFETY: takes nothing. It commits the layers above.
            let () = unsafe { msg_send![class(c"CATransaction"), flush] };
            Self(context)
        }

        fn id(&self) -> LayerContextId {
            // SAFETY: a `CAContext` returns a `uint32_t`.
            LayerContextId(unsafe { msg_send![&self.0, contextId] })
        }
    }

    /// With contexts of this process, which need no server that runs. The numbers are in pixels, two for each point.
    #[test]
    fn a_context_is_drawn_over_what_is_there_and_cut_off_at_its_area() {
        load().unwrap();
        let functions = Functions::find().unwrap();
        let server = RenderServer { functions };
        let mut renderer = server.renderer().unwrap();
        let size = PixelSize::new(80, 60);
        let pixels = Pixels::new(80 * 60 * 4);
        let whole = PixelBox::from(size);
        autorelease_pool(|| {
            // Black at the bottom left, and white that is larger than the window.
            let below = Drawn::square((0.0, 0.0), 20.0, 0.0);
            let above = Drawn::square((-5.0, -5.0), 100.0, 1.0);
            let mut draw = |context: &Drawn, area| {
                let context = server.context(context.id()).expect("it was committed");
                renderer.draw(&context, &pixels, size, PixelScale::new(2.0), area)
            };
            // The gray and the alpha of a pixel, from the top left.
            let at = |x: usize, y: usize| {
                let pixel = (y * 80 + x) * 4;
                let bytes = pixels.to_vec();
                (bytes[pixel], bytes[pixel + 3])
            };
            const NOTHING: (u8, u8) = (0, 0);
            const BLACK: (u8, u8) = (0, 255);
            const WHITE: (u8, u8) = (255, 255);
            assert_eq!(draw(&below, whole).unwrap(), None);
            assert_eq!([at(0, 59), at(39, 20)], [BLACK; 2]);
            assert_eq!([at(0, 19), at(40, 59)], [NOTHING; 2]);

            // The right end of the black, and what is right of it, with the last row of neither.
            let area = PixelBox::new(euclid::point2(30, 10), euclid::point2(50, 59));
            draw(&above, area).unwrap();
            assert_eq!([at(30, 10), at(49, 10), at(30, 58), at(49, 58)], [WHITE; 4]);
            assert_eq!([at(29, 58), at(30, 59)], [BLACK; 2]);
            assert_eq!(
                [at(29, 10), at(30, 9), at(50, 58), at(49, 59)],
                [NOTHING; 4]
            );

            // Where the upper one is transparent, the lower one stays as it was.
            pixels.clear();
            let dot = Drawn::square((10.0, 0.0), 5.0, 1.0);
            draw(&below, whole).unwrap();
            draw(&dot, whole).unwrap();
            assert_eq!([at(20, 50), at(29, 59)], [WHITE; 2]);
            assert_eq!([at(19, 59), at(30, 59), at(20, 49), at(39, 20)], [BLACK; 4]);
            assert_eq!([at(0, 19), at(40, 59)], [NOTHING; 2]);
        });
    }

    #[test]
    fn the_next_drawing_is_never_in_the_past_and_may_never_come() {
        assert_eq!(wait(10.0, 10.5), Some(Duration::from_millis(500)));
        assert_eq!(wait(10.0, 9.0), Some(Duration::ZERO));
        assert_eq!(wait(10.0, f64::INFINITY), None);
        assert_eq!(wait(10.0, f64::NAN), None);
    }
}
