//! Minimal Rust `cdylib` NIF library callable from `.cer` via `fast_math:add/2` and `fast_math:reverse_str/1`.

const TAG_I64: u32 = 1;
const TAG_STRING: u32 = 5;
const TAG_ERROR: u32 = 255;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NifValue {
    pub tag: u32,
    pub _pad: u32,
    pub data: u64,
    pub len: u64,
}

#[no_mangle]
pub extern "C" fn ucell_nif_abi_version() -> u32 {
    1
}

#[no_mangle]
pub unsafe extern "C" fn ucell_nif_free(ptr: *mut u8, len: usize) {
    if !ptr.is_null() && len > 0 {
        let _ = Vec::from_raw_parts(ptr, len, len);
    }
}

fn return_owned_string(s: String, out: *mut NifValue, tag: u32) {
    let mut bytes = s.into_bytes().into_boxed_slice();
    let ptr = bytes.as_mut_ptr();
    let len = bytes.len();
    std::mem::forget(bytes);
    unsafe {
        *out = NifValue { tag, _pad: 0, data: ptr as u64, len: len as u64 };
    }
}

#[no_mangle]
pub unsafe extern "C" fn ucell_nif_add(args: *const NifValue, argc: usize, out: *mut NifValue) -> i32 {
    if argc != 2 {
        return_owned_string("add expects 2 i64 args".into(), out, TAG_ERROR);
        return 1;
    }
    let slice = std::slice::from_raw_parts(args, argc);
    let a = slice[0].data as i64;
    let b = slice[1].data as i64;
    *out = NifValue { tag: TAG_I64, _pad: 0, data: a.wrapping_add(b) as u64, len: 0 };
    0
}

#[no_mangle]
pub unsafe extern "C" fn ucell_nif_reverse_str(args: *const NifValue, argc: usize, out: *mut NifValue) -> i32 {
    if argc != 1 {
        return_owned_string("reverse_str expects 1 String arg".into(), out, TAG_ERROR);
        return 1;
    }
    let slice = std::slice::from_raw_parts(args, argc);
    let raw = std::slice::from_raw_parts(slice[0].data as *const u8, slice[0].len as usize);
    let Ok(text) = std::str::from_utf8(raw) else {
        return_owned_string("invalid utf8".into(), out, TAG_ERROR);
        return 1;
    };
    let reversed: String = text.chars().rev().collect();
    return_owned_string(reversed, out, TAG_STRING);
    0
}
