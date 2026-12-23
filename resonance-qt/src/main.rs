//! Resonance, Qt 6 frontend. The UI is written in C++ (Qt Widgets, see `cpp/`)
//! and talks to the shared Rust core through the `Backend` QObject.
mod bridge;
mod state;

#[cfg(test)]
mod icon_tests;

use std::ffi::{CString, c_char, c_int};

unsafe extern "C" {
    fn resonance_run(argc: c_int, argv: *mut *mut c_char) -> c_int;
}

fn main() {
    let args: Vec<CString> = std::env::args_os()
        .map(|a| {
            use std::os::unix::ffi::OsStrExt;
            CString::new(a.as_bytes()).unwrap_or_default()
        })
        .collect();
    let mut argv: Vec<*mut c_char> = args.iter().map(|a| a.as_ptr() as *mut c_char).collect();
    argv.push(std::ptr::null_mut());
    // SAFETY: `args` outlives the call and argv is null-terminated.
    let code = unsafe { resonance_run(args.len() as c_int, argv.as_mut_ptr()) };
    std::process::exit(code);
}
