//! The interface for the Worker. Only bytes are passed, so wasm-bindgen is not needed.
//!
//! Write the log to `alloc(len)` and call `analyze(ptr, len)`, which frees it. The JSON of the result is at
//! `result_ptr()`, with a length of `result_len()`.

use std::cell::RefCell;

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

#[unsafe(no_mangle)]
extern "C" fn alloc(len: usize) -> *mut u8 {
    Box::into_raw(vec![0u8; len].into_boxed_slice()).cast()
}

/// # Safety
/// `ptr` must come from `alloc(len)` and must not have been passed to this function before.
#[unsafe(no_mangle)]
unsafe extern "C" fn analyze(ptr: *mut u8, len: usize) {
    let log = unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len)) };
    let json = serde_json::to_vec(&crate::analyze(&log)).expect("The result has only string keys");
    RESULT.set(json);
}

#[unsafe(no_mangle)]
extern "C" fn result_ptr() -> *const u8 {
    RESULT.with_borrow(|r| r.as_ptr())
}

#[unsafe(no_mangle)]
extern "C" fn result_len() -> usize {
    RESULT.with_borrow(|r| r.len())
}
