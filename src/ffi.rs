use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_uint, c_ushort};
use std::path::PathBuf;

extern "C" {
    fn mtk_core_init() -> c_int;
    fn mtk_core_ready() -> c_int;
    fn mtk_core_version() -> *const c_char;
    fn mtk_core_reset();
    fn mtk_core_ops() -> u64;
    fn mtk_core_last_error() -> *const c_char;

    fn mtk_file_hash(
        path: *const c_char,
        crc32_out: *mut c_uint,
        crc16_out: *mut c_ushort,
        size_out: *mut u64,
    ) -> c_int;
    fn mtk_scan_usb(out: *mut c_char, outlen: usize) -> c_int;
    fn mtk_scan_serial(out: *mut c_char, outlen: usize) -> c_int;
    fn mtk_find_payload(
        dir: *const c_char,
        out: *mut c_char,
        outlen: usize,
        size_out: *mut u64,
        crc32_out: *mut c_uint,
    ) -> c_int;
    fn mtk_path_exists(path: *const c_char) -> c_int;
}

pub fn init() -> bool {
    unsafe { mtk_core_init() == 1 }
}

pub fn ready() -> bool {
    unsafe { mtk_core_ready() == 1 }
}

pub fn version() -> String {
    unsafe { cstr_to_string(mtk_core_version()) }
}

pub fn reset() {
    unsafe { mtk_core_reset() }
}

pub fn ops() -> u64 {
    unsafe { mtk_core_ops() }
}

pub fn last_error() -> String {
    unsafe { cstr_to_string(mtk_core_last_error()) }
}

unsafe fn cstr_to_string(p: *const c_char) -> String {
    if p.is_null() {
        return String::new();
    }
    CStr::from_ptr(p).to_string_lossy().into_owned()
}

#[derive(Clone, Debug)]
pub struct HashInfo {
    pub path: PathBuf,
    pub size: u64,
    pub crc32: u32,
    pub crc16: u16,
}

pub fn hash_file(path: &str) -> Option<HashInfo> {
    let cpath = CString::new(path).ok()?;
    let mut crc32 = 0u32;
    let mut crc16 = 0u16;
    let mut size = 0u64;
    let ok = unsafe { mtk_file_hash(cpath.as_ptr(), &mut crc32, &mut crc16, &mut size) };
    if ok == 1 {
        Some(HashInfo {
            path: PathBuf::from(path),
            size,
            crc32,
            crc16,
        })
    } else {
        None
    }
}

#[derive(Clone, Debug)]
pub struct ScanResult {
    pub count: i32,
    pub text: String,
}

fn scan_with(f: unsafe extern "C" fn(*mut c_char, usize) -> c_int) -> ScanResult {
    let mut buf = vec![0u8; 8192];
    let count = unsafe { f(buf.as_mut_ptr() as *mut c_char, buf.len()) };
    let text = String::from_utf8_lossy(&buf)
        .trim_end_matches('\0')
        .trim()
        .to_string();
    ScanResult { count, text }
}

pub fn scan_usb() -> ScanResult {
    scan_with(mtk_scan_usb)
}

pub fn scan_serial() -> ScanResult {
    scan_with(mtk_scan_serial)
}

#[derive(Clone, Debug)]
pub struct PayloadInfo {
    pub path: String,
    pub size: u64,
    pub crc32: u32,
}

pub fn find_payload(dir: &str) -> Option<PayloadInfo> {
    let cdir = CString::new(dir).ok()?;
    let mut buf = vec![0u8; 4096];
    let mut size = 0u64;
    let mut crc32 = 0u32;
    let ok = unsafe {
        mtk_find_payload(
            cdir.as_ptr(),
            buf.as_mut_ptr() as *mut c_char,
            buf.len(),
            &mut size,
            &mut crc32,
        )
    };
    if ok == 1 {
        let path = String::from_utf8_lossy(&buf)
            .trim_end_matches('\0')
            .to_string();
        Some(PayloadInfo { path, size, crc32 })
    } else {
        None
    }
}

pub fn path_exists(path: &str) -> bool {
    match CString::new(path) {
        Ok(c) => unsafe { mtk_path_exists(c.as_ptr()) == 1 },
        Err(_) => false,
    }
}
