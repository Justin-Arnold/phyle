//! User and group names for numeric ids, from the system's user database.

use std::ffi::{c_char, c_int, CStr};
use std::mem::MaybeUninit;
use std::ptr;

const BUFFER_LEN: usize = 4096;

/// The login name of `uid`, if the user database knows it.
pub(super) fn user(uid: u32) -> Option<String> {
    lookup(
        |record, buffer, len, found| {
            // SAFETY: every pointer is valid for the call and `len` is the
            // buffer's length.
            unsafe { libc::getpwuid_r(uid, record, buffer, len, found) }
        },
        |passwd: &libc::passwd| passwd.pw_name,
    )
}

/// The name of group `gid`, if the user database knows it.
pub(super) fn group(gid: u32) -> Option<String> {
    lookup(
        |record, buffer, len, found| {
            // SAFETY: every pointer is valid for the call and `len` is the
            // buffer's length.
            unsafe { libc::getgrgid_r(gid, record, buffer, len, found) }
        },
        |group: &libc::group| group.gr_name,
    )
}

/// Runs one of the reentrant `get…_r` lookups with a scratch buffer, and
/// reads the name out of the record it fills in.
fn lookup<R>(
    call: impl FnOnce(*mut R, *mut c_char, usize, *mut *mut R) -> c_int,
    name_of: impl FnOnce(&R) -> *const c_char,
) -> Option<String> {
    let mut record = MaybeUninit::<R>::uninit();
    let mut found = ptr::null_mut();
    let mut buffer = vec![c_char::default(); BUFFER_LEN];

    let status = call(
        record.as_mut_ptr(),
        buffer.as_mut_ptr(),
        buffer.len(),
        &mut found,
    );

    if status != 0 || found.is_null() {
        return None;
    }

    // SAFETY: a zero status with a record found means the call filled it in.
    let record = unsafe { record.assume_init() };
    let name = name_of(&record);

    if name.is_null() {
        return None;
    }

    // SAFETY: the name is a NUL-terminated string inside `buffer`, which is
    // still alive.
    Some(
        unsafe { CStr::from_ptr(name) }
            .to_string_lossy()
            .into_owned(),
    )
}
