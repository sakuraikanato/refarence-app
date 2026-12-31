use crate::layout::Screen;
use std::{mem::size_of, ptr};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*},
};

pub fn screens() -> Vec<Screen> {
    unsafe extern "system" fn callback(
        monitor: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> i32 {
        // SAFETY: EnumDisplayMonitors invokes this synchronously with our Vec.
        unsafe {
            let out = &mut *(data as *mut Vec<Screen>);
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(monitor, &mut info.monitorInfo) == 0 {
                return 1;
            }
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            let scale = (x as f32 / 96.).max(1.);
            let m = info.monitorInfo.rcMonitor;
            let w = info.monitorInfo.rcWork;
            let local = |x: i32, y: i32| [(x - m.left) as f32 / scale, (y - m.top) as f32 / scale];
            let screen = Screen {
                id: info
                    .szDevice
                    .iter()
                    .fold(0u64, |a, &c| a.wrapping_mul(31).wrapping_add(c as u64)),
                origin: [m.left as f32, m.top as f32],
                size: local(m.right, m.bottom),
                work_min: local(w.left, w.top),
                work_max: local(w.right, w.bottom),
                scale,
            };
            if info.monitorInfo.dwFlags & 1 != 0 {
                out.insert(0, screen)
            } else {
                out.push(screen)
            }
            1
        }
    }
    let mut out = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(callback),
            &mut out as *mut _ as LPARAM,
        );
    }
    out
}
pub fn dragging() -> bool {
    unsafe { GetAsyncKeyState(VK_LBUTTON as i32) < 0 }
}
