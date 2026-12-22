//! Minimal, zero-dependency Objective-C, AppKit, CoreGraphics, CoreFoundation,
//! and Mach/POSIX FFI helpers for macOS `wallper-core`.

#![allow(non_camel_case_types, non_snake_case, dead_code)]

use std::ffi::{CString, c_char, c_double, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::ptr::{null, null_mut};

pub type Id = *mut c_void;
pub type Class = *mut c_void;
pub type Sel = *mut c_void;
pub type Imp = *const c_void;
pub type CFTypeRef = *const c_void;
pub type CFArrayRef = *const c_void;
pub type CFDictionaryRef = *const c_void;
pub type CFStringRef = *const c_void;
pub type CFNumberRef = *const c_void;
pub type CFBooleanRef = *const c_void;
pub type CGDirectDisplayID = u32;
pub type CGWindowLevel = i32;
pub type CGWindowLevelKey = i32;
pub type CGWindowListOption = u32;
pub type CGWindowID = u32;
pub type CGEventSourceRef = *mut c_void;
pub type CGEventSourceStateID = i32;
pub type CGMouseButton = u32;

pub const YES: i8 = 1;
pub const NO: i8 = 0;

// NSApplicationActivationPolicy
pub const NS_APPLICATION_ACTIVATION_POLICY_ACCESSORY: c_long = 1;

// NSWindowStyleMask
pub const NS_WINDOW_STYLE_MASK_BORDERLESS: c_ulong = 0;

// NSBackingStoreType
pub const NS_BACKING_STORE_BUFFERED: c_ulong = 2;

// NSWindowCollectionBehavior
pub const NS_WINDOW_COLLECTION_BEHAVIOR_CAN_JOIN_ALL_SPACES: c_ulong = 1 << 0;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_STATIONARY: c_ulong = 1 << 4;
pub const NS_WINDOW_COLLECTION_BEHAVIOR_IGNORES_CYCLE: c_ulong = 1 << 6;

// NSWindowOrderingMode
pub const NS_WINDOW_BELOW: c_long = -1;
pub const NS_WINDOW_OUT: c_long = 0;
pub const NS_WINDOW_ABOVE: c_long = 1;

// NSEventMaskAny
pub const NS_EVENT_MASK_ANY: u64 = u64::MAX;

// NSStatusBar length
pub const NS_VARIABLE_STATUS_ITEM_LENGTH: c_double = -1.0;
pub const NS_SQUARE_STATUS_ITEM_LENGTH: c_double = -2.0;

// CGWindowLevelKey
pub const K_CG_DESKTOP_WINDOW_LEVEL_KEY: CGWindowLevelKey = 2;

// CGWindowListOption
pub const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: CGWindowListOption = 1 << 0;
pub const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: CGWindowListOption = 1 << 4;

// CGEventSourceStateID & CGMouseButton
pub const K_CG_EVENT_SOURCE_STATE_HID_SYSTEM_STATE: CGEventSourceStateID = 1;
pub const K_CG_MOUSE_BUTTON_LEFT: CGMouseButton = 0;

// CoreFoundation constants
pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
pub const K_CF_NUMBER_SINT32_TYPE: c_long = 3;
pub const K_CF_NUMBER_SINT64_TYPE: c_long = 4;
pub const K_CF_NUMBER_FLOAT64_TYPE: c_long = 6;

// POSIX flock constants
pub const LOCK_EX: c_int = 2;
pub const LOCK_NB: c_int = 4;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGPoint {
    pub x: c_double,
    pub y: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGSize {
    pub width: c_double,
    pub height: c_double,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct TimeValue {
    pub seconds: i32,
    pub microseconds: i32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct MachTaskBasicInfo {
    pub virtual_size: u64,
    pub resident_size: u64,
    pub resident_size_max: u64,
    pub user_time: TimeValue,
    pub system_time: TimeValue,
    pub policy: i32,
    pub suspend_count: i32,
}

pub const MACH_TASK_BASIC_INFO: u32 = 20;
pub const MACH_TASK_BASIC_INFO_COUNT: u32 =
    (core::mem::size_of::<MachTaskBasicInfo>() / core::mem::size_of::<u32>()) as u32;

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Tm {
    pub tm_sec: c_int,
    pub tm_min: c_int,
    pub tm_hour: c_int,
    pub tm_mday: c_int,
    pub tm_mon: c_int,
    pub tm_year: c_int,
    pub tm_wday: c_int,
    pub tm_yday: c_int,
    pub tm_isdst: c_int,
    pub tm_gmtoff: c_long,
    pub tm_zone: *const c_char,
}

#[link(name = "objc", kind = "dylib")]
unsafe extern "C" {
    pub fn objc_getClass(name: *const c_char) -> Class;
    pub fn sel_registerName(name: *const c_char) -> Sel;
    pub fn objc_msgSend();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_fpret();
    #[cfg(target_arch = "x86_64")]
    pub fn objc_msgSend_stret();
    pub fn objc_allocateClassPair(superclass: Class, name: *const c_char, extra_bytes: usize) -> Class;
    pub fn objc_registerClassPair(cls: Class);
    pub fn class_addMethod(cls: Class, name: Sel, imp: Imp, types: *const c_char) -> i8;
    pub fn objc_autoreleasePoolPush() -> *mut c_void;
    pub fn objc_autoreleasePoolPop(pool: *mut c_void);
}

#[link(name = "AppKit", kind = "framework")]
unsafe extern "C" {}

#[link(name = "Foundation", kind = "framework")]
unsafe extern "C" {}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    pub fn CGMainDisplayID() -> CGDirectDisplayID;
    pub fn CGDisplayBounds(display: CGDirectDisplayID) -> CGRect;
    pub fn CGWindowLevelForKey(key: CGWindowLevelKey) -> CGWindowLevel;
    pub fn CGWindowListCopyWindowInfo(
        option: CGWindowListOption,
        relative_to_window: CGWindowID,
    ) -> CFArrayRef;
    pub fn CGRectMakeWithDictionaryRepresentation(
        dict: CFDictionaryRef,
        rect: *mut CGRect,
    ) -> c_uchar;
    pub fn CGEventSourceButtonState(state_id: CGEventSourceStateID, button: CGMouseButton) -> c_uchar;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFArrayGetCount(the_array: CFArrayRef) -> c_long;
    pub fn CFArrayGetValueAtIndex(the_array: CFArrayRef, idx: c_long) -> *const c_void;
    pub fn CFDictionaryGetValue(the_dict: CFDictionaryRef, key: *const c_void) -> *const c_void;
    pub fn CFStringCreateWithCString(
        alloc: *const c_void,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFStringRef;
    pub fn CFStringGetCString(
        the_string: CFStringRef,
        buffer: *mut c_char,
        buffer_size: c_long,
        encoding: u32,
    ) -> c_uchar;
    pub fn CFNumberGetValue(
        number: CFNumberRef,
        the_type: c_long,
        value_ptr: *mut c_void,
    ) -> c_uchar;
    pub fn CFBooleanGetValue(boolean: CFBooleanRef) -> c_uchar;
    pub fn CFGetTypeID(cf: CFTypeRef) -> c_ulong;
    pub fn CFBooleanGetTypeID() -> c_ulong;
    pub fn CFNumberGetTypeID() -> c_ulong;
    pub fn CFStringGetTypeID() -> c_ulong;
    pub fn CFDictionaryGetTypeID() -> c_ulong;
}

#[link(name = "System", kind = "dylib")]
unsafe extern "C" {
    static mach_task_self_: c_uint;
    pub fn task_info(
        target_task: c_uint,
        flavor: u32,
        task_info_out: *mut c_void,
        task_info_out_cnt: *mut u32,
    ) -> c_int;
    pub fn time(t: *mut c_long) -> c_long;
    pub fn localtime_r(timep: *const c_long, result: *mut Tm) -> *mut Tm;
    pub fn flock(fd: c_int, operation: c_int) -> c_int;
}

#[inline]
pub unsafe fn mach_task_self() -> c_uint {
    unsafe { mach_task_self_ }
}

/// Helper to call `objc_msgSend` with an explicit typed function signature.
#[inline]
pub unsafe fn class(name: &str) -> Class {
    let c = CString::new(name).unwrap();
    unsafe { objc_getClass(c.as_ptr()) }
}

#[inline]
pub unsafe fn sel(name: &str) -> Sel {
    let c = CString::new(name).unwrap();
    unsafe { sel_registerName(c.as_ptr()) }
}

#[inline]
pub unsafe fn msg_send_id0(obj: Id, s: Sel) -> Id {
    let f: unsafe extern "C" fn(Id, Sel) -> Id = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

#[inline]
pub unsafe fn msg_send_void0(obj: Id, s: Sel) {
    let f: unsafe extern "C" fn(Id, Sel) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

#[inline]
pub unsafe fn msg_send_void_bool(obj: Id, s: Sel, v: bool) {
    let f: unsafe extern "C" fn(Id, Sel, i8) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, if v { YES } else { NO }) }
}

#[inline]
pub unsafe fn msg_send_void_id(obj: Id, s: Sel, a: Id) {
    let f: unsafe extern "C" fn(Id, Sel, Id) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

#[inline]
pub unsafe fn msg_send_id_id(obj: Id, s: Sel, a: Id) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id) -> Id = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

#[inline]
pub unsafe fn msg_send_void_long(obj: Id, s: Sel, a: c_long) {
    let f: unsafe extern "C" fn(Id, Sel, c_long) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

#[inline]
pub unsafe fn msg_send_void_ulong(obj: Id, s: Sel, a: c_ulong) {
    let f: unsafe extern "C" fn(Id, Sel, c_ulong) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

#[inline]
pub unsafe fn msg_send_void_f64(obj: Id, s: Sel, a: c_double) {
    let f: unsafe extern "C" fn(Id, Sel, c_double) = unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, a) }
}

#[inline]
pub unsafe fn msg_send_f64_0(obj: Id, s: Sel) -> c_double {
    #[cfg(target_arch = "x86_64")]
    let ptr = objc_msgSend_fpret as *const ();
    #[cfg(not(target_arch = "x86_64"))]
    let ptr = objc_msgSend as *const ();
    let f: unsafe extern "C" fn(Id, Sel) -> c_double = unsafe { core::mem::transmute(ptr) };
    unsafe { f(obj, s) }
}

#[inline]
pub unsafe fn msg_send_rect0(obj: Id, s: Sel) -> CGRect {
    #[cfg(target_arch = "x86_64")]
    {
        let f: unsafe extern "C" fn(*mut CGRect, Id, Sel) =
            unsafe { core::mem::transmute(objc_msgSend_stret as *const ()) };
        let mut out = CGRect::default();
        unsafe { f(&mut out, obj, s) };
        out
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
            unsafe { core::mem::transmute(objc_msgSend as *const ()) };
        unsafe { f(obj, s) }
    }
}

#[inline]
pub unsafe fn msg_send_point0(obj: Id, s: Sel) -> CGPoint {
    let f: unsafe extern "C" fn(Id, Sel) -> CGPoint =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s) }
}

#[inline]
pub unsafe fn msg_send_void_size(obj: Id, s: Sel, size: CGSize) {
    let f: unsafe extern "C" fn(Id, Sel, CGSize) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, size) }
}

#[inline]
pub unsafe fn msg_send_void_rect_bool(obj: Id, s: Sel, rect: CGRect, display: bool) {
    let f: unsafe extern "C" fn(Id, Sel, CGRect, i8) =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect, if display { YES } else { NO }) }
}

#[inline]
pub unsafe fn msg_send_init_window(
    obj: Id,
    s: Sel,
    rect: CGRect,
    style: c_ulong,
    backing: c_ulong,
    defer: bool,
) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, CGRect, c_ulong, c_ulong, i8) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect, style, backing, if defer { YES } else { NO }) }
}

#[inline]
pub unsafe fn msg_send_init_view(obj: Id, s: Sel, rect: CGRect) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, CGRect) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, rect) }
}

#[inline]
pub unsafe fn msg_send_id_f64(obj: Id, s: Sel, v: c_double) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, c_double) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, v) }
}

#[inline]
pub unsafe fn msg_send_id_utf8(obj: Id, s: Sel, utf8: *const c_char) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, utf8) }
}

#[inline]
pub unsafe fn msg_send_id_bytes(obj: Id, s: Sel, bytes: *const c_void, len: c_ulong) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, *const c_void, c_ulong) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, bytes, len) }
}

#[inline]
pub unsafe fn msg_send_init_menu_item(
    obj: Id,
    s: Sel,
    title: Id,
    action: Sel,
    key_equiv: Id,
) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, Id, Sel, Id) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(obj, s, title, action, key_equiv) }
}

#[inline]
pub unsafe fn msg_send_next_event(
    app: Id,
    s: Sel,
    mask: u64,
    until_date: Id,
    mode: Id,
    dequeue: bool,
) -> Id {
    let f: unsafe extern "C" fn(Id, Sel, u64, Id, Id, i8) -> Id =
        unsafe { core::mem::transmute(objc_msgSend as *const ()) };
    unsafe { f(app, s, mask, until_date, mode, if dequeue { YES } else { NO }) }
}

#[inline]
pub unsafe fn nsstring(text: &str) -> Id {
    let c = CString::new(text).unwrap_or_else(|_| CString::new("").unwrap());
    unsafe { msg_send_id_utf8(class("NSString"), sel("stringWithUTF8String:"), c.as_ptr()) }
}

/// Runs a closure inside an Objective-C `@autoreleasepool` so transient AppKit
/// objects created during event polling don't accumulate memory.
#[inline]
pub fn autoreleasepool<R>(f: impl FnOnce() -> R) -> R {
    let pool = unsafe { objc_autoreleasePoolPush() };
    let out = f();
    unsafe { objc_autoreleasePoolPop(pool) };
    out
}

/// Returns current local wall-clock time as fractional hours `[0.0, 24.0)`.
pub fn local_time_hours() -> f32 {
    unsafe {
        let mut now: c_long = 0;
        time(&mut now);
        let mut out = Tm::default();
        if !localtime_r(&now, &mut out).is_null() {
            return out.tm_hour as f32 + out.tm_min as f32 / 60.0 + out.tm_sec as f32 / 3600.0;
        }
    }
    12.0
}

/// RAII wrapper around a `CFStringRef` created for dictionary lookups.
pub struct OwnedCFString(pub CFStringRef);

impl OwnedCFString {
    pub fn new(s: &str) -> Self {
        let c = CString::new(s).unwrap();
        let r = unsafe { CFStringCreateWithCString(null(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8) };
        Self(r)
    }
}

impl Drop for OwnedCFString {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) };
        }
    }
}

pub unsafe fn cf_dict_get_i64(dict: CFDictionaryRef, key: CFStringRef) -> Option<i64> {
    if dict.is_null() || key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFNumberGetTypeID() } {
        return None;
    }
    let mut out: i64 = 0;
    let ok = unsafe { CFNumberGetValue(val, K_CF_NUMBER_SINT64_TYPE, (&mut out as *mut i64).cast()) };
    if ok != 0 { Some(out) } else { None }
}

pub unsafe fn cf_dict_get_f64(dict: CFDictionaryRef, key: CFStringRef) -> Option<f64> {
    if dict.is_null() || key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFNumberGetTypeID() } {
        return None;
    }
    let mut out: f64 = 0.0;
    let ok = unsafe { CFNumberGetValue(val, K_CF_NUMBER_FLOAT64_TYPE, (&mut out as *mut f64).cast()) };
    if ok != 0 { Some(out) } else { None }
}

pub unsafe fn cf_dict_get_bool(dict: CFDictionaryRef, key: CFStringRef) -> Option<bool> {
    if dict.is_null() || key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFBooleanGetTypeID() } {
        return None;
    }
    Some(unsafe { CFBooleanGetValue(val) } != 0)
}

pub unsafe fn cf_dict_get_rect(dict: CFDictionaryRef, key: CFStringRef) -> Option<CGRect> {
    if dict.is_null() || key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFDictionaryGetTypeID() } {
        return None;
    }
    let mut rect = CGRect::default();
    let ok = unsafe { CGRectMakeWithDictionaryRepresentation(val, &mut rect) };
    if ok != 0 { Some(rect) } else { None }
}

pub unsafe fn cf_dict_get_string(dict: CFDictionaryRef, key: CFStringRef) -> Option<String> {
    if dict.is_null() || key.is_null() {
        return None;
    }
    let val = unsafe { CFDictionaryGetValue(dict, key) };
    if val.is_null() || unsafe { CFGetTypeID(val) != CFStringGetTypeID() } {
        return None;
    }
    let mut buf = [0u8; 256];
    let ok = unsafe {
        CFStringGetCString(
            val,
            buf.as_mut_ptr().cast::<c_char>(),
            buf.len() as c_long,
            K_CF_STRING_ENCODING_UTF8,
        )
    };
    if ok == 0 {
        return None;
    }
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    Some(String::from_utf8_lossy(&buf[..len]).into_owned())
}

/// Returns the primary display's `NSScreen` (`[NSScreen screens][0]`, the one
/// holding the menu bar and matching `CGMainDisplayID`). Unlike `mainScreen`,
/// this does not follow keyboard focus across monitors.
pub unsafe fn primary_screen() -> Id {
    unsafe {
        let screens = msg_send_id0(class("NSScreen"), sel("screens"));
        if !screens.is_null() {
            let first = msg_send_id0(screens, sel("firstObject"));
            if !first.is_null() {
                return first;
            }
        }
        msg_send_id0(class("NSScreen"), sel("mainScreen"))
    }
}

pub fn shared_nsapp() -> Id {
    unsafe {
        let app = msg_send_id0(class("NSApplication"), sel("sharedApplication"));
        if app.is_null() { null_mut() } else { app }
    }
}
