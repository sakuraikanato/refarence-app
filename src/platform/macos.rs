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
