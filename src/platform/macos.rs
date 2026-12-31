use crate::layout::Screen;
unsafe extern "C" {
    fn rv_screens(out: *mut Screen, count: usize) -> usize;
    fn rv_dragging() -> bool;
}
pub fn screens() -> Vec<Screen> {
    let mut out = vec![Screen::default(); 32];
    // SAFETY: the bridge writes no more than count repr(C) entries on the UI thread.
    let n = unsafe { rv_screens(out.as_mut_ptr(), out.len()) };
    out.truncate(n);
    out
}
pub fn dragging() -> bool {
    unsafe { rv_dragging() }
}

use super::{Candidate, State};
use std::ffi::{CStr, c_char, c_void};

pub struct Key(usize);
type Visitor = unsafe extern "C" fn(*mut c_void, usize, *const c_char, *const c_char, *const u8);
unsafe extern "C" {
    fn rv_allowed() -> bool;
    fn rv_windows(ctx: *mut c_void, add: Visitor);
    fn rv_state(key: usize) -> i32;
    fn rv_retain(key: usize);
    fn rv_release(key: usize);
    fn rv_equal(a: usize, b: usize) -> bool;
    fn rv_raise_group();
}

// Each Key owns one retain on an AXUIElement, including across list refreshes.
impl Clone for Key {
    fn clone(&self) -> Self {
        unsafe {
            rv_retain(self.0);
        }
        Self(self.0)
    }
}
impl Drop for Key {
    fn drop(&mut self) {
        unsafe { rv_release(self.0) }
    }
}
impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        unsafe { rv_equal(self.0, other.0) }
    }
}
pub fn permitted() -> bool {
    unsafe { rv_allowed() }
}
pub fn candidates() -> Vec<Candidate> {
    unsafe extern "C" fn add(
        data: *mut c_void,
        key: usize,
        app: *const c_char,
        title: *const c_char,
        icon: *const u8,
    ) {
        // The bridge keeps strings and 32x32 RGBA bytes alive until the callback returns.
        unsafe {
            let out = &mut *data.cast::<Vec<Candidate>>();
            rv_retain(key);
            out.push(Candidate {
                key: Key(key),
                app: CStr::from_ptr(app).to_string_lossy().into_owned(),
                title: CStr::from_ptr(title).to_string_lossy().into_owned(),
                icon: (!icon.is_null()).then(|| {
                    egui::ColorImage::from_rgba_premultiplied(
                        [32, 32],
                        std::slice::from_raw_parts(icon, 4096),
                    )
                }),
            });
        }
    }
    let mut out = Vec::new();
    unsafe {
        rv_windows((&mut out as *mut Vec<Candidate>).cast(), add);
    }
    out
}
pub fn state(key: &Key) -> State {
    match unsafe { rv_state(key.0) } {
        0 => State::Closed,
        1 => State::Minimized,
        3 => State::Foreground,
        _ => State::Inactive,
    }
}
pub fn raise_group() {
    unsafe { rv_raise_group() }
}

pub fn modern_image(data: &[u8]) -> Result<image::RgbaImage, &'static str> {
    unsafe extern "C" {
        fn rv_decode(bytes: *const u8, len: usize, w: *mut u32, h: *mut u32, out: *mut u8) -> bool;
    }
    let (mut w, mut h) = (0, 0);
    let read =
        |w: &mut u32, h: &mut u32, out| unsafe { rv_decode(data.as_ptr(), data.len(), w, h, out) };
    if !read(&mut w, &mut h, std::ptr::null_mut()) {
        return Err(crate::images::INVALID);
    }
    crate::images::validate(w, h)?;
    let mut image = image::RgbaImage::new(w, h);
    // The bridge checks the dimensions again before writing the allocated RGBA buffer.
    if !read(&mut w, &mut h, image.as_mut_ptr()) {
        return Err(crate::images::INVALID);
    }
    for p in image.pixels_mut() {
        let a = p[3] as u32;
        if a > 0 && a < 255 {
            for v in &mut p.0[..3] {
                *v = ((*v as u32 * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    Ok(image)
}
