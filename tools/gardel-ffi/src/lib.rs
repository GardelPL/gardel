//! Types for Gardel shims written in Rust (spec §11.7, task G.5).
//!
//! A shim is a crate named in `[native].rust` of a package's `Gardel.toml`. It exports each
//! foreign routine as a `#[no_mangle] pub extern "C"` function with the C signature of
//! §11.7, and keeps the contract a C shim keeps:
//!
//! - a `BYTES` argument is borrowed for the call ([`BytesIn`]); keep no pointer to it;
//! - a `BYTES` result comes from Gardel's allocator ([`BytesOut`], through
//!   `gardel_ffi_bytes_new`), never from Rust's;
//! - no panic unwinds into C: [`guard`] turns one into a status where the routine reports
//!   one (a `RESULT[IO_ERROR, A]` result, or a native service); a panic anywhere else aborts
//!   the process at the `extern "C"` boundary.
//!
//! - a handle's value lives in a [`Handle`], which keeps the closed flag of a `close`, so a
//!   call through a closed handle gives [`CLOSED`] and not undefined behaviour.
//!
//! `gardelc ffi-bindings <MODULE>` writes a module of compile-time checks, so a shim whose
//! signature does not match its Gardel declaration fails `cargo build`.
//!
//! The crate has no dependencies. `gardel_ffi_bytes_new` is defined by the program Gardel
//! generates, so the crate links only into a Gardel program, not into a test binary of its
//! own.

use std::ffi::c_void;
use std::ops::Deref;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

/// `gardel_bytes` of `gardel_ffi.h`: a `BYTES` value crossing to Gardel.
#[repr(C)]
#[allow(non_camel_case_types)]
pub struct gardel_bytes {
    pub data: *mut u8,
    pub len: usize,
    pub owner: *mut c_void,
}

extern "C" {
    /// Defined by the generated program, on top of Gardel's allocator.
    fn gardel_ffi_bytes_new(len: usize) -> gardel_bytes;
}

/// The status of a routine returning `RESULT[IO_ERROR, A]`, or of a native service: [`OK`]
/// is `Ok`, any other value `s` is `Error(OsError(s))`.
pub type Status = i32;

/// `GARDEL_FFI_OK`.
pub const OK: Status = 0;

/// The status [`guard`] gives when the code it runs panics.
pub const PANICKED: Status = 70;

/// The status of a call through a handle after its `close` (spec §11.7, Handles).
pub const CLOSED: Status = 71;

/// A `BYTES` or `STRING` argument, borrowed for the call.
#[derive(Clone, Copy)]
pub struct BytesIn<'a>(&'a [u8]);

impl<'a> BytesIn<'a> {
    /// The argument Gardel passed as `ptr` and `len`.
    ///
    /// # Safety
    ///
    /// `ptr` must be valid for `len` bytes for `'a`, which holds for the arguments of a
    /// foreign routine during the call.
    pub unsafe fn new(ptr: *const u8, len: usize) -> Self {
        if len == 0 || ptr.is_null() {
            Self(&[])
        } else {
            // SAFETY: the caller promises `ptr` is valid for `len` bytes.
            Self(unsafe { std::slice::from_raw_parts(ptr, len) })
        }
    }

    pub fn as_slice(&self) -> &'a [u8] {
        self.0
    }

    /// The text of a `STRING` argument, which Gardel passes as UTF-8.
    pub fn as_str(&self) -> Option<&'a str> {
        std::str::from_utf8(self.0).ok()
    }
}

impl Deref for BytesIn<'_> {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.0
    }
}

/// A `BYTES` result, allocated by Gardel's runtime. Hand it to Gardel with
/// [`into_raw`](BytesOut::into_raw); a `BytesOut` dropped instead is not freed, since a shim
/// never frees Gardel's memory.
pub struct BytesOut(gardel_bytes);

impl BytesOut {
    /// `len` bytes, all zero.
    pub fn new(len: usize) -> Self {
        // SAFETY: `gardel_ffi_bytes_new` returns `len` writable bytes (and never fails: the
        // runtime stops the program when memory runs out).
        let b = unsafe { gardel_ffi_bytes_new(len) };
        if len > 0 {
            // SAFETY: `b.data` holds `len` bytes.
            unsafe { std::ptr::write_bytes(b.data, 0, len) };
        }
        Self(b)
    }

    /// A copy of `bytes`.
    pub fn from_slice(bytes: &[u8]) -> Self {
        let mut out = Self::new(bytes.len());
        out.as_mut_slice().copy_from_slice(bytes);
        out
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        if self.0.len == 0 {
            &mut []
        } else {
            // SAFETY: `data` holds `len` bytes that only this value refers to.
            unsafe { std::slice::from_raw_parts_mut(self.0.data, self.0.len) }
        }
    }

    /// The value to return to Gardel, or to write through a routine's out pointer.
    pub fn into_raw(self) -> gardel_bytes {
        self.0
    }
}

/// Runs `f` and gives its status: [`OK`] for `Ok(())`, `s` for `Err(s)`, and [`PANICKED`]
/// if `f` panics, so the panic does not reach C. Rust's panic message is still printed on
/// standard error, to help find the bug.
///
/// For a routine that returns a status: `RESULT[IO_ERROR, A]`, or a native service. Write
/// the result through the out pointer inside `f`, so nothing is written when it panics.
pub fn guard<F: FnOnce() -> Result<(), Status>>(f: F) -> Status {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(())) => OK,
        Ok(Err(s)) => s,
        Err(_) => PANICKED,
    }
}

/// The value behind a foreign handle (spec §11.7, Handles): a Gardel type declared with
/// `foreign handle "release"` crosses as the pointer [`Handle::new`] gives.
///
/// Gardel calls the release symbol once, when the last reference goes or at the end of the
/// program, possibly on another thread than the one that made the handle (hence `T: Send`).
/// The library's `close` may come first, and more than once; after it, every call through
/// the handle gives [`CLOSED`].
///
/// ```ignore
/// #[no_mangle]
/// pub unsafe extern "C" fn gsqlite_release(db: *mut c_void) {
///     unsafe { Handle::<rusqlite::Connection>::release(db) }
/// }
/// ```
pub struct Handle<T: Send> {
    value: Mutex<Option<T>>,
}

impl<T: Send> Handle<T> {
    /// The pointer to give Gardel for `value`. (It returns the raw pointer, not `Self`: a
    /// handle lives in Gardel's hands from here on.)
    #[allow(clippy::new_ret_no_self)]
    pub fn new(value: T) -> *mut c_void {
        Box::into_raw(Box::new(Handle { value: Mutex::new(Some(value)) })) as *mut c_void
    }

    /// Runs `f` on the value, or gives [`CLOSED`] after a `close`.
    ///
    /// # Safety
    ///
    /// `ptr` must come from [`Handle::new`] with the same `T` and not be released yet, which
    /// holds for a handle Gardel passes to a foreign routine.
    pub unsafe fn with<R>(ptr: *mut c_void, f: impl FnOnce(&mut T) -> Result<R, Status>) -> Result<R, Status> {
        // SAFETY: the caller promises `ptr` is a live `Handle<T>`.
        let h = unsafe { &*(ptr as *const Handle<T>) };
        // A panic in an earlier `f` (caught by `guard`) leaves the value as it was.
        let mut v = h.value.lock().unwrap_or_else(|e| e.into_inner());
        match v.as_mut() {
            Some(t) => f(t),
            None => Err(CLOSED),
        }
    }

    /// Drops the value now; a second `close` does nothing.
    ///
    /// # Safety
    ///
    /// As for [`Handle::with`].
    pub unsafe fn close(ptr: *mut c_void) {
        // SAFETY: the caller promises `ptr` is a live `Handle<T>`.
        let h = unsafe { &*(ptr as *const Handle<T>) };
        let value = h.value.lock().unwrap_or_else(|e| e.into_inner()).take();
        drop(value);
    }

    /// Frees the handle, and the value if it was not closed: the body of a release symbol.
    ///
    /// # Safety
    ///
    /// `ptr` must come from [`Handle::new`] with the same `T`, and is not used again. Gardel
    /// calls a release symbol once per handle.
    pub unsafe fn release(ptr: *mut c_void) {
        // SAFETY: the caller promises `ptr` came from `Box::into_raw` in `new`.
        drop(unsafe { Box::from_raw(ptr as *mut Handle<T>) });
    }
}
