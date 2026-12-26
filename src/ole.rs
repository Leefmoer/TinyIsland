//! Minimal OLE drag source: exposes CF_HDROP through a hand-written
//! IDataObject + IDropSource vtable so files can be dragged from the island
//! back to Explorer / the desktop (cut & paste naturally handled by the target).

#![allow(non_snake_case)]

use crate::win::{self, BOOL, DWORD, HWND};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

pub const DROPEFFECT_COPY: DWORD = 1;
pub const DROPEFFECT_MOVE: DWORD = 2;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001u32 as i32;
const E_NOINTERFACE: i32 = 0x8000_4002u32 as i32;
const DV_E_FORMATETC: i32 = 0x8004_0064u32 as i32;
const OLE_E_ADVISENOTSUPPORTED: i32 = 0x8004_0003u32 as i32;
const DRAGDROP_S_DROP: i32 = 0x0004_0100;
const DRAGDROP_S_CANCEL: i32 = 0x0004_0101;
const DRAGDROP_S_USEDEFAULTCURSORS: i32 = 0x0004_0102;

const TYMED_HGLOBAL: DWORD = 1;
const DVASPECT_CONTENT: DWORD = 1;
const DATADIR_GET: DWORD = 1;

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> win::GUID {
    win::GUID { Data1: d1, Data2: d2, Data3: d3, Data4: d4 }
}
const IID_IUNKNOWN: win::GUID = guid(0, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDATAOBJECT: win::GUID = guid(0x0000_010E, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDROPSOURCE: win::GUID = guid(0x0000_0127, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IENUMFORMATETC: win::GUID = guid(0x0000_0103, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
const IID_IDROPTARGET: win::GUID = guid(0x0000_0122, 0, 0, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);

fn guid_eq(a: *const win::GUID, b: &win::GUID) -> bool {
    if a.is_null() {
        return false;
    }
    unsafe {
        (*a).Data1 == b.Data1 && (*a).Data2 == b.Data2 && (*a).Data3 == b.Data3 && (*a).Data4 == b.Data4
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FORMATETC {
    pub cf_format: u16,
    pub ptd: *mut c_void,
    pub dw_aspect: DWORD,
    pub lindex: i32,
    pub tymed: DWORD,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct STGMEDIUM {
    pub tymed: DWORD,
    pub u: isize,
    pub p_unk_for_release: *mut c_void,
}

#[repr(C)]
struct DropFiles {
    p_files: DWORD,
    pt_x: i32,
    pt_y: i32,
    f_nc: i32,
    f_wide: i32,
}

// ---------------- EnumFORMATETC ----------------

#[repr(C)]
struct EnumFormat {
    vtbl: *const IEnumFormatVtbl,
    refs: i32,
    idx: usize,
}

#[repr(C)]
struct IEnumFormatVtbl {
    qi: unsafe extern "system" fn(*mut EnumFormat, *const win::GUID, *mut *mut c_void) -> i32,
    addref: unsafe extern "system" fn(*mut EnumFormat) -> u32,
    release: unsafe extern "system" fn(*mut EnumFormat) -> u32,
    next: unsafe extern "system" fn(*mut EnumFormat, u32, *mut FORMATETC, *mut u32) -> i32,
    skip: unsafe extern "system" fn(*mut EnumFormat, u32) -> i32,
    reset: unsafe extern "system" fn(*mut EnumFormat) -> i32,
    clone: unsafe extern "system" fn(*mut EnumFormat, *mut *mut EnumFormat) -> i32,
}

static ENUM_VTBL: IEnumFormatVtbl = IEnumFormatVtbl {
    qi: enum_qi,
    addref: enum_addref,
    release: enum_release,
    next: enum_next,
    skip: enum_skip,
    reset: enum_reset,
    clone: enum_clone,
};

unsafe extern "system" fn enum_qi(this: *mut EnumFormat, iid: *const win::GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IENUMFORMATETC) {
        *out = this as *mut c_void;
        enum_addref(this);
        S_OK
    } else {
        *out = ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn enum_addref(this: *mut EnumFormat) -> u32 {
    (*this).refs += 1;
    (*this).refs as u32
}
unsafe extern "system" fn enum_release(this: *mut EnumFormat) -> u32 {
    (*this).refs -= 1;
    if (*this).refs <= 0 {
        drop(Box::from_raw(this));
        0
    } else {
        (*this).refs as u32
    }
}
fn hdrop_format() -> FORMATETC {
    FORMATETC { cf_format: win::CF_HDROP as u16, ptd: ptr::null_mut(), dw_aspect: DVASPECT_CONTENT, lindex: -1, tymed: TYMED_HGLOBAL }
}
unsafe extern "system" fn enum_next(this: *mut EnumFormat, celt: u32, rgelt: *mut FORMATETC, fetched: *mut u32) -> i32 {
    let mut n = 0u32;
    while n < celt && (*this).idx == 0 {
        if !rgelt.is_null() {
            *rgelt.offset(n as isize) = hdrop_format();
        }
        (*this).idx = 1;
        n += 1;
    }
    if !fetched.is_null() {
        *fetched = n;
    }
    if n == celt { S_OK } else { S_FALSE }
}
unsafe extern "system" fn enum_skip(this: *mut EnumFormat, celt: u32) -> i32 {
    if (*this).idx == 0 && celt >= 1 {
        (*this).idx = 1;
    }
    if (*this).idx == 1 { S_OK } else { S_FALSE }
}
unsafe extern "system" fn enum_reset(this: *mut EnumFormat) -> i32 {
    (*this).idx = 0;
    S_OK
}
unsafe extern "system" fn enum_clone(this: *mut EnumFormat, out: *mut *mut EnumFormat) -> i32 {
    if out.is_null() {
        return E_NOTIMPL;
    }
    let b = Box::new(EnumFormat { vtbl: &ENUM_VTBL, refs: 1, idx: (*this).idx });
    *out = Box::into_raw(b);
    S_OK
}

// ---------------- IDataObject ----------------

#[repr(C)]
pub struct DataObject {
    vtbl: *const IDataObjectVtbl,
    refs: i32,
    files: Vec<String>,
}

#[repr(C)]
struct IDataObjectVtbl {
    qi: unsafe extern "system" fn(*mut DataObject, *const win::GUID, *mut *mut c_void) -> i32,
    addref: unsafe extern "system" fn(*mut DataObject) -> u32,
    release: unsafe extern "system" fn(*mut DataObject) -> u32,
    get_data: unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut STGMEDIUM) -> i32,
    get_data_here: unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut STGMEDIUM) -> i32,
    query_get_data: unsafe extern "system" fn(*mut DataObject, *const FORMATETC) -> i32,
    get_canonical_format_etc: unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *mut FORMATETC) -> i32,
    set_data: unsafe extern "system" fn(*mut DataObject, *const FORMATETC, *const STGMEDIUM, BOOL) -> i32,
    enum_format_etc: unsafe extern "system" fn(*mut DataObject, DWORD, *mut *mut EnumFormat) -> i32,
    dadvise: unsafe extern "system" fn(*mut DataObject, *const FORMATETC, DWORD, *mut c_void, *mut DWORD) -> i32,
    dunadvise: unsafe extern "system" fn(*mut DataObject, DWORD) -> i32,
    enum_dadvise: unsafe extern "system" fn(*mut DataObject, *mut *mut c_void) -> i32,
}

static DATA_VTBL: IDataObjectVtbl = IDataObjectVtbl {
    qi: data_qi,
    addref: data_addref,
    release: data_release,
    get_data: data_get_data,
    get_data_here: data_get_data_here,
    query_get_data: data_query_get_data,
    get_canonical_format_etc: data_get_canonical,
    set_data: data_set_data,
    enum_format_etc: data_enum_format_etc,
    dadvise: data_dadvise,
    dunadvise: data_dunadvise,
    enum_dadvise: data_enum_dadvise,
};

unsafe extern "system" fn data_qi(this: *mut DataObject, iid: *const win::GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDATAOBJECT) {
        *out = this as *mut c_void;
        data_addref(this);
        S_OK
    } else {
        *out = ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn data_addref(this: *mut DataObject) -> u32 {
    (*this).refs += 1;
    (*this).refs as u32
}
unsafe extern "system" fn data_release(this: *mut DataObject) -> u32 {
    (*this).refs -= 1;
    if (*this).refs <= 0 {
        drop(Box::from_raw(this));
        0
    } else {
        (*this).refs as u32
    }
}
fn fmt_ok(pfmt: *const FORMATETC) -> bool {
    if pfmt.is_null() {
        return false;
    }
    unsafe {
        let f = &*pfmt;
        f.cf_format == win::CF_HDROP as u16 && (f.tymed & TYMED_HGLOBAL) != 0
    }
}
unsafe extern "system" fn data_query_get_data(_this: *mut DataObject, pfmt: *const FORMATETC) -> i32 {
    if fmt_ok(pfmt) { S_OK } else { DV_E_FORMATETC }
}
unsafe extern "system" fn data_get_data(this: *mut DataObject, pfmt: *const FORMATETC, out: *mut STGMEDIUM) -> i32 {
    if out.is_null() || !fmt_ok(pfmt) {
        return DV_E_FORMATETC;
    }
    let mut units: Vec<u16> = Vec::new();
    for f in &(*this).files {
        units.extend(f.encode_utf16());
        units.push(0);
    }
    units.push(0);
    let bytes = 20 + units.len() * 2;
    let h = win::GlobalAlloc(win::GMEM_MOVEABLE | win::GMEM_ZEROINIT, bytes);
    if h == 0 {
        return 0x8007_0008u32 as i32; // E_OUTOFMEMORY
    }
    let p = win::GlobalLock(h) as *mut u8;
    if p.is_null() {
        win::GlobalFree(h);
        return 0x8007_0008u32 as i32;
    }
    let df = DropFiles { p_files: 20, pt_x: 0, pt_y: 0, f_nc: 0, f_wide: 1 };
    ptr::copy_nonoverlapping(&df as *const DropFiles as *const u8, p, 20);
    ptr::copy_nonoverlapping(units.as_ptr() as *const u8, p.add(20), units.len() * 2);
    win::GlobalUnlock(h);
    *out = STGMEDIUM { tymed: TYMED_HGLOBAL, u: h as isize, p_unk_for_release: ptr::null_mut() };
    S_OK
}
unsafe extern "system" fn data_get_data_here(_this: *mut DataObject, _pfmt: *const FORMATETC, _out: *mut STGMEDIUM) -> i32 {
    E_NOTIMPL
}
unsafe extern "system" fn data_get_canonical(_this: *mut DataObject, _pfmt: *const FORMATETC, _out: *mut FORMATETC) -> i32 {
    E_NOTIMPL
}
unsafe extern "system" fn data_set_data(_this: *mut DataObject, _pfmt: *const FORMATETC, _m: *const STGMEDIUM, _rel: BOOL) -> i32 {
    E_NOTIMPL
}
unsafe extern "system" fn data_enum_format_etc(_this: *mut DataObject, dir: DWORD, out: *mut *mut EnumFormat) -> i32 {
    if dir != DATADIR_GET || out.is_null() {
        return E_NOTIMPL;
    }
    let b = Box::new(EnumFormat { vtbl: &ENUM_VTBL, refs: 1, idx: 0 });
    *out = Box::into_raw(b);
    S_OK
}
unsafe extern "system" fn data_dadvise(_this: *mut DataObject, _pfmt: *const FORMATETC, _adv: DWORD, _sink: *mut c_void, _conn: *mut DWORD) -> i32 {
    OLE_E_ADVISENOTSUPPORTED
}
unsafe extern "system" fn data_dunadvise(_this: *mut DataObject, _conn: DWORD) -> i32 {
    OLE_E_ADVISENOTSUPPORTED
}
unsafe extern "system" fn data_enum_dadvise(_this: *mut DataObject, _out: *mut *mut c_void) -> i32 {
    E_NOTIMPL
}

// ---------------- IDropSource ----------------

#[repr(C)]
struct DropSource {
    vtbl: *const IDropSourceVtbl,
    refs: i32,
}

#[repr(C)]
struct IDropSourceVtbl {
    qi: unsafe extern "system" fn(*mut DropSource, *const win::GUID, *mut *mut c_void) -> i32,
    addref: unsafe extern "system" fn(*mut DropSource) -> u32,
    release: unsafe extern "system" fn(*mut DropSource) -> u32,
    query_continue_drag: unsafe extern "system" fn(*mut DropSource, BOOL, DWORD) -> i32,
    give_feedback: unsafe extern "system" fn(*mut DropSource, DWORD) -> i32,
}

static SRC_VTBL: IDropSourceVtbl = IDropSourceVtbl {
    qi: src_qi,
    addref: src_addref,
    release: src_release,
    query_continue_drag: src_query_continue_drag,
    give_feedback: src_give_feedback,
};

unsafe extern "system" fn src_qi(this: *mut DropSource, iid: *const win::GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDROPSOURCE) {
        *out = this as *mut c_void;
        src_addref(this);
        S_OK
    } else {
        *out = ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn src_addref(this: *mut DropSource) -> u32 {
    (*this).refs += 1;
    (*this).refs as u32
}
unsafe extern "system" fn src_release(this: *mut DropSource) -> u32 {
    (*this).refs -= 1;
    if (*this).refs <= 0 {
        drop(Box::from_raw(this));
        0
    } else {
        (*this).refs as u32
    }
}
unsafe extern "system" fn src_query_continue_drag(_this: *mut DropSource, esc: BOOL, keys: DWORD) -> i32 {
    if esc != 0 {
        return DRAGDROP_S_CANCEL;
    }
    if (keys & (1 | 2)) == 0 { // MK_LBUTTON | MK_RBUTTON released -> drop
        return DRAGDROP_S_DROP;
    }
    S_OK
}
unsafe extern "system" fn src_give_feedback(_this: *mut DropSource, _effect: DWORD) -> i32 {
    DRAGDROP_S_USEDEFAULTCURSORS
}

/// Start an OLE file drag for `paths`. Returns the resulting DROPEFFECT.
pub unsafe fn do_file_drag(hwnd: HWND, paths: &[String]) -> DWORD {
    if paths.is_empty() {
        return 0;
    }
    let data = Box::into_raw(Box::new(DataObject {
        vtbl: &DATA_VTBL, refs: 1, files: paths.to_vec(),
    }));
    let src = Box::into_raw(Box::new(DropSource { vtbl: &SRC_VTBL, refs: 1 }));
    let mut effect: DWORD = DROPEFFECT_COPY | DROPEFFECT_MOVE;
    // NOTE: the calling thread must have called OleInitialize (not just
    // CoInitializeEx), otherwise DoDragDrop fails with CO_E_NOTINITIALIZED.
    // Tell our own drop target to ignore this drag so it does not treat an
    // in-island drag-out as an external desktop drop.
    ACTIVE_SOURCE.store(data as isize, Ordering::Relaxed);
    win::DoDragDrop(
        data as *mut c_void, src as *mut c_void,
        DROPEFFECT_COPY | DROPEFFECT_MOVE, &mut effect,
    );
    ACTIVE_SOURCE.store(0, Ordering::Relaxed);
    data_release(data);
    src_release(src);
    let _ = hwnd;
    effect
}

// ---------------- IDropTarget (desktop → island) ----------------

/// Files dragged in from Explorer arrive through this drop target. Unlike the
/// old `WM_DROPFILES` path it tells us as soon as the pointer enters the
/// island, so a collapsed island can expand to the icons page immediately.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct POINTL {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
struct DropTarget {
    vtbl: *const IDropTargetVtbl,
    refs: i32,
}

#[repr(C)]
struct IDropTargetVtbl {
    qi: unsafe extern "system" fn(*mut DropTarget, *const win::GUID, *mut *mut c_void) -> i32,
    addref: unsafe extern "system" fn(*mut DropTarget) -> u32,
    release: unsafe extern "system" fn(*mut DropTarget) -> u32,
    drag_enter: unsafe extern "system" fn(*mut DropTarget, *mut c_void, DWORD, POINTL, *mut DWORD) -> i32,
    drag_over: unsafe extern "system" fn(*mut DropTarget, DWORD, POINTL, *mut DWORD) -> i32,
    drag_leave: unsafe extern "system" fn(*mut DropTarget) -> i32,
    drop: unsafe extern "system" fn(*mut DropTarget, *mut c_void, DWORD, POINTL, *mut DWORD) -> i32,
}

static DT_VTBL: IDropTargetVtbl = IDropTargetVtbl {
    qi: dt_qi,
    addref: dt_addref,
    release: dt_release,
    drag_enter: dt_drag_enter,
    drag_over: dt_drag_over,
    drag_leave: dt_drag_leave,
    drop: dt_drop,
};

/// IDataObject of the drag currently started by ourselves (0 = none).
static ACTIVE_SOURCE: AtomicIsize = AtomicIsize::new(0);
/// True between DragEnter (accepted CF_HDROP) and DragLeave/Drop.
static FILES_OVER: AtomicBool = AtomicBool::new(false);

unsafe extern "system" fn dt_qi(this: *mut DropTarget, iid: *const win::GUID, out: *mut *mut c_void) -> i32 {
    if out.is_null() {
        return E_NOINTERFACE;
    }
    if guid_eq(iid, &IID_IUNKNOWN) || guid_eq(iid, &IID_IDROPTARGET) {
        *out = this as *mut c_void;
        dt_addref(this);
        S_OK
    } else {
        *out = ptr::null_mut();
        E_NOINTERFACE
    }
}
unsafe extern "system" fn dt_addref(this: *mut DropTarget) -> u32 {
    (*this).refs += 1;
    (*this).refs as u32
}
unsafe extern "system" fn dt_release(this: *mut DropTarget) -> u32 {
    (*this).refs -= 1;
    if (*this).refs <= 0 {
        drop(Box::from_raw(this));
        0
    } else {
        (*this).refs as u32
    }
}

fn external_file_drag(data: *mut c_void) -> bool {
    !data.is_null() && data as isize != ACTIVE_SOURCE.load(Ordering::Relaxed)
}

unsafe fn data_has_hdrop(data: *mut c_void) -> bool {
    if data.is_null() {
        return false;
    }
    let vtbl = *(data as *mut *const IDataObjectVtbl);
    if vtbl.is_null() {
        return false;
    }
    let query: unsafe extern "system" fn(*mut c_void, *const FORMATETC) -> i32 =
        std::mem::transmute((*vtbl).query_get_data);
    let f = hdrop_format();
    query(data, &f) == S_OK
}

unsafe extern "system" fn dt_drag_enter(_this: *mut DropTarget, data: *mut c_void, _keys: DWORD,
    _pt: POINTL, effect: *mut DWORD) -> i32 {
    let ok = external_file_drag(data) && data_has_hdrop(data);
    FILES_OVER.store(ok, Ordering::Relaxed);
    if !effect.is_null() {
        *effect = if ok { DROPEFFECT_COPY } else { 0 };
    }
    if ok {
        crate::files_drag_enter();
    }
    S_OK
}
unsafe extern "system" fn dt_drag_over(_this: *mut DropTarget, _keys: DWORD, _pt: POINTL,
    effect: *mut DWORD) -> i32 {
    let ok = FILES_OVER.load(Ordering::Relaxed);
    if !effect.is_null() {
        *effect = if ok { DROPEFFECT_COPY } else { 0 };
    }
    if ok {
        crate::files_drag_over();
    }
    S_OK
}
unsafe extern "system" fn dt_drag_leave(_this: *mut DropTarget) -> i32 {
    let was = FILES_OVER.swap(false, Ordering::Relaxed);
    if was {
        crate::files_drag_leave();
    }
    S_OK
}
unsafe extern "system" fn dt_drop(_this: *mut DropTarget, data: *mut c_void, _keys: DWORD,
    _pt: POINTL, effect: *mut DWORD) -> i32 {
    let was = FILES_OVER.swap(false, Ordering::Relaxed);
    let ok = was && external_file_drag(data);
    if !ok {
        if !effect.is_null() {
            *effect = 0;
        }
        return S_OK;
    }
    let vtbl = *(data as *mut *const IDataObjectVtbl);
    let get_data: unsafe extern "system" fn(*mut c_void, *const FORMATETC, *mut STGMEDIUM) -> i32 =
        std::mem::transmute((*vtbl).get_data);
    let f = hdrop_format();
    let mut medium = STGMEDIUM { tymed: 0, u: 0, p_unk_for_release: ptr::null_mut() };
    if get_data(data, &f, &mut medium) != S_OK || medium.u == 0 {
        if !effect.is_null() {
            *effect = 0;
        }
        return S_OK;
    }
    let paths = crate::query_drop_paths(medium.u as win::HDROP);
    win::ReleaseStgMedium(&mut medium as *mut STGMEDIUM as *mut c_void);
    crate::files_drop_paths(&paths);
    if !effect.is_null() {
        *effect = DROPEFFECT_COPY;
    }
    S_OK
}

/// Register the island window as an OLE file drop target. Returns the HRESULT
/// from `RegisterDragDrop` (0 on success).
pub unsafe fn register_drop_target(hwnd: HWND) -> i32 {
    let dt = Box::into_raw(Box::new(DropTarget { vtbl: &DT_VTBL, refs: 1 }));
    let hr = win::RegisterDragDrop(hwnd, dt as *mut c_void);
    // RegisterDragDrop takes its own reference on success; drop our initial one.
    dt_release(dt);
    hr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_object_offers_hdrop() {
        unsafe {
            let obj = Box::into_raw(Box::new(DataObject {
                vtbl: &DATA_VTBL, refs: 1, files: vec!["C:\\a b\\x.lnk".into()],
            }));
            let mut pv: *mut c_void = ptr::null_mut();
            assert_eq!(data_qi(obj, &IID_IDATAOBJECT, &mut pv), S_OK);
            assert_eq!(pv, obj as *mut c_void);
            let f = FORMATETC { cf_format: 15, ptd: ptr::null_mut(), dw_aspect: 1, lindex: -1, tymed: 1 };
            assert_eq!(data_query_get_data(obj, &f), S_OK);
            let mut m = STGMEDIUM { tymed: 0, u: 0, p_unk_for_release: ptr::null_mut() };
            assert_eq!(data_get_data(obj, &f, &mut m), S_OK);
            assert_eq!(m.tymed, 1);
            let sz = win::GlobalSize(m.u as isize);
            let p = win::GlobalLock(m.u as isize) as *const u8;
            assert!(!p.is_null());
            let hdr = std::slice::from_raw_parts(p, 20);
            assert_eq!(u32::from_le_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]), 20);
            assert_eq!(hdr[16], 1); // fWide = TRUE
            let mut units = Vec::new();
            let mut i = 20usize;
            while i + 1 < sz {
                let u = u16::from_le_bytes([*p.add(i), *p.add(i + 1)]);
                if u == 0 { break; }
                units.push(u);
                i += 2;
            }
            assert_eq!(String::from_utf16(&units).unwrap(), "C:\\a b\\x.lnk");
            win::GlobalUnlock(m.u as isize);
            win::GlobalFree(m.u as isize);

            let bad = FORMATETC { cf_format: 1, ..f };
            assert_eq!(data_query_get_data(obj, &bad), DV_E_FORMATETC);
            let mut n: *mut c_void = 1 as *mut c_void;
            assert_eq!(data_qi(obj, &IID_IDROPSOURCE, &mut n), E_NOINTERFACE);
            assert_eq!(n, ptr::null_mut());
            data_release(obj);
            data_release(obj);

            // EnumFORMATETC yields exactly one CF_HDROP entry.
            let obj2 = Box::into_raw(Box::new(DataObject {
                vtbl: &DATA_VTBL, refs: 1, files: vec!["C:\\x.txt".into()],
            }));
            let mut en: *mut EnumFormat = ptr::null_mut();
            assert_eq!(data_enum_format_etc(obj2, DATADIR_GET, &mut en), S_OK);
            let mut out = FORMATETC { cf_format: 0, ptd: ptr::null_mut(), dw_aspect: 0, lindex: 0, tymed: 0 };
            let mut fetched = 0u32;
            assert_eq!(enum_next(en, 2, &mut out, &mut fetched), S_FALSE);
            assert_eq!(fetched, 1);
            assert_eq!(out.cf_format, 15);
            assert_eq!(out.tymed, 1);
            enum_release(en);
            data_release(obj2);
        }
    }

    #[test]
    fn drop_target_accepts_external_files_and_rejects_self_drags() {
        unsafe {
            // `this` is never dereferenced by the callbacks exercised here.
            let mut dummy = DropTarget { vtbl: &DT_VTBL, refs: 1 };
            let this = &mut dummy as *mut DropTarget;

            // Build an IDataObject using our own DataObject implementation.
            let obj = Box::into_raw(Box::new(DataObject {
                vtbl: &DATA_VTBL, refs: 1, files: vec!["C:////x////a.lnk".into()],
            }));
            let data = obj as *mut c_void;
            assert!(data_has_hdrop(data));

            // External CF_HDROP drag: accepted with COPY effect.
            let mut eff = 0xDEAD_BEEFu32;
            dt_drag_enter(this, data, 1, POINTL { x: 10, y: 10 }, &mut eff);
            assert_eq!(eff, DROPEFFECT_COPY);
            assert!(FILES_OVER.load(Ordering::Relaxed));
            dt_drag_over(this, 1, POINTL { x: 12, y: 14 }, &mut eff);
            assert_eq!(eff, DROPEFFECT_COPY);
            // Leave clears the over state.
            dt_drag_leave(this);
            assert!(!FILES_OVER.load(Ordering::Relaxed));

            // Our own drag-out (ACTIVE_SOURCE) must be rejected so an in-island
            // drag never triggers the desktop-drop expansion / drop handler.
            ACTIVE_SOURCE.store(data as isize, Ordering::Relaxed);
            let mut eff2 = 0xDEAD_BEEFu32;
            dt_drag_enter(this, data, 1, POINTL { x: 10, y: 10 }, &mut eff2);
            assert_eq!(eff2, 0);
            assert!(!FILES_OVER.load(Ordering::Relaxed));
            ACTIVE_SOURCE.store(0, Ordering::Relaxed);

            // Null / non-file data is rejected too.
            let mut eff3 = 0xDEAD_BEEFu32;
            dt_drag_enter(this, ptr::null_mut(), 1, POINTL { x: 0, y: 0 }, &mut eff3);
            assert_eq!(eff3, 0);
            assert!(!FILES_OVER.load(Ordering::Relaxed));

            data_release(obj);
        }
    }

    #[test]
    fn drop_source_cancels_on_escape_and_drops_on_release() {
        unsafe {
            let src = Box::into_raw(Box::new(DropSource { vtbl: &SRC_VTBL, refs: 1 }));
            assert_eq!(src_query_continue_drag(src, 1, 1), DRAGDROP_S_CANCEL);
            assert_eq!(src_query_continue_drag(src, 0, 0), DRAGDROP_S_DROP);
            assert_eq!(src_query_continue_drag(src, 0, 1), S_OK);
            assert_eq!(src_give_feedback(src, 1), DRAGDROP_S_USEDEFAULTCURSORS);
            src_release(src);
        }
    }
}
