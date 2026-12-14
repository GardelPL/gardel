//! The shim of `HASH` (src/hash.gdl): FNV-1a by hand, SHA-256 from the `sha2` crate.

use gardel_ffi::{gardel_bytes, BytesIn, BytesOut};
use sha2::{Digest, Sha256};

/// Checks, written by `gardelc ffi-bindings HASH`, that each function below has the
/// signature its Gardel declaration gives.
mod gardel_hash;

/// `HASH.fnv1a`: pure, so it must be total and keep no state.
#[no_mangle]
pub unsafe extern "C" fn ghash_fnv1a(ptr: *const u8, len: usize) -> u64 {
    // SAFETY: Gardel passes `len` bytes at `ptr`, borrowed for the call.
    let data = unsafe { BytesIn::new(ptr, len) };
    data.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// `HASH.sha256`: 32 bytes, allocated by Gardel's runtime, as its `ensure` requires.
#[no_mangle]
pub unsafe extern "C" fn ghash_sha256(ptr: *const u8, len: usize) -> gardel_bytes {
    // SAFETY: as above.
    let data = unsafe { BytesIn::new(ptr, len) };
    BytesOut::from_slice(&Sha256::digest(data.as_slice())).into_raw()
}
