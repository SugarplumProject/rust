//! What several frameworks share: the untyped pointer, the option of a socket and the autorelease pool.

use std::ffi::c_void;

/// An untyped pointer in a Darwin C ABI.
pub type Raw = *mut c_void;

/// Make a write to the socket `fd` whose peer is gone fail with `EPIPE`, rather than raise `SIGPIPE` in the process.
///
/// # Errors
/// If the system refuses the option.
pub fn set_no_sigpipe(fd: std::os::fd::BorrowedFd<'_>) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let on: libc::c_int = 1;
    // SAFETY: `fd` is a descriptor the caller keeps open for the call, `on` is a live `c_int` and its size is the
    // option's length.
    let result = unsafe {
        libc::setsockopt(
            fd.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_NOSIGPIPE,
            (&raw const on).cast(),
            libc::socklen_t::try_from(size_of::<libc::c_int>()).unwrap_or(4),
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Run `operation` inside an Objective-C autorelease pool.
pub fn autorelease_pool<T>(operation: impl FnOnce() -> T + objc2::rc::AutoreleaseSafe) -> T {
    objc2::rc::autoreleasepool(|_| operation())
}
