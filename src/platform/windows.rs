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

use super::{Candidate, State};
use windows_sys::Win32::{
    Graphics::Dwm::*,
    System::Threading::*,
    UI::{Shell::*, WindowsAndMessaging::*},
};

#[derive(Clone, PartialEq)]
pub struct Key {
    handle: usize,
    pid: u32,
    thread: u32,
}

pub fn permitted() -> bool {
    true
} // Win32 desktop window enumeration requires no extra permission.

fn owner(hwnd: HWND) -> Key {
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    Key {
        handle: hwnd as usize,
        pid,
        thread,
    }
}

fn visible_windows() -> Vec<Key> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> i32 {
        unsafe {
            if IsWindowVisible(hwnd) == 0 || hwnd == GetShellWindow() {
                return 1;
            }
            let mut cloaked = 0u32;
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                (&mut cloaked as *mut u32).cast(),
                4,
            );
            if cloaked == 0 {
                (*(data as *mut Vec<Key>)).push(owner(hwnd));
            }
        }
        1
    }
    let mut windows = Vec::new();
    unsafe {
        EnumWindows(Some(collect), &mut windows as *mut _ as LPARAM);
    }
    windows
}

fn app_info(pid: u32) -> Option<(String, Option<egui::ColorImage>)> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = vec![0u16; 32768];
        let mut len = path.len() as u32 - 1;
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
        let path_str = String::from_utf16_lossy(&path[..len as usize]);
        let app = std::path::Path::new(&path_str)
            .file_stem()?
            .to_string_lossy()
            .into_owned();
        let mut info: SHFILEINFOW = std::mem::zeroed();
        let mut icon = None;
        if SHGetFileInfoW(
            path.as_ptr(),
            0,
            &mut info,
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON,
        ) != 0
            && !info.hIcon.is_null()
        {
            let dc = CreateCompatibleDC(ptr::null_mut());
            let mut bmi: BITMAPINFO = std::mem::zeroed();
            bmi.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            bmi.bmiHeader.biWidth = 32;
            bmi.bmiHeader.biHeight = -32;
            bmi.bmiHeader.biPlanes = 1;
            bmi.bmiHeader.biBitCount = 32;
            let mut pixels = ptr::null_mut();
            let bitmap =
                CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut pixels, ptr::null_mut(), 0);
            if !bitmap.is_null() {
                let previous = SelectObject(dc, bitmap);
                std::ptr::write_bytes(pixels.cast::<u8>(), 0, 4096);
                if DrawIconEx(dc, 0, 0, info.hIcon, 32, 32, 0, ptr::null_mut(), DI_NORMAL) != 0 {
                    GdiFlush();
                    let rgba = std::slice::from_raw_parts_mut(pixels.cast::<u8>(), 4096);
                    for px in rgba.as_chunks_mut::<4>().0 {
                        px.swap(0, 2);
                    }
                    icon = Some(egui::ColorImage::from_rgba_premultiplied([32, 32], rgba));
                }
                SelectObject(dc, previous);
                DeleteObject(bitmap);
            }
            DeleteDC(dc);
            DestroyIcon(info.hIcon);
        }
        Some((app, icon))
    }
}

pub fn candidates() -> Vec<Candidate> {
    visible_windows()
        .into_iter()
        .filter_map(|key| {
            let hwnd = key.handle as HWND;
            if key.pid == std::process::id() {
                return None;
            }
            let mut title = [0; 1024];
            let len = unsafe {
                if !GetWindow(hwnd, GW_OWNER).is_null()
                    || (GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32
                        & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE))
                        != 0
                {
                    return None;
                }
                let mut class = [0; 128];
                let n = GetClassNameW(hwnd, class.as_mut_ptr(), 128);
                if matches!(
                    String::from_utf16_lossy(&class[..n as usize]).as_str(),
                    "#32770" | "Shell_TrayWnd" | "Progman" | "WorkerW"
                ) {
                    return None;
                }
                GetWindowTextW(hwnd, title.as_mut_ptr(), 1024)
            };
            if len <= 0 {
                return None;
            }
            let (app, icon) = app_info(key.pid)?;
            Some(Candidate {
                key,
                title: String::from_utf16_lossy(&title[..len as usize]),
                app,
                icon,
            })
        })
        .collect()
}

pub fn state(key: &Key) -> State {
    let hwnd = key.handle as HWND;
    unsafe {
        if IsWindow(hwnd) == 0 || owner(hwnd) != *key {
            State::Closed
        } else if IsIconic(hwnd) != 0 {
            State::Minimized
        } else if GetForegroundWindow() == hwnd
            && IsWindowEnabled(hwnd) != 0
            && IsWindowVisible(hwnd) != 0
        {
            State::Foreground
        } else {
            State::Inactive
        }
    }
}
pub fn raise_group() {
    unsafe {
        let foreground = GetForegroundWindow();
        if owner(foreground).pid != std::process::id() {
            return;
        }
        let mut after = foreground;
        for key in visible_windows() {
            let hwnd = key.handle as HWND;
            if key.pid == std::process::id() && hwnd != foreground && IsIconic(hwnd) == 0 {
                SetWindowPos(
                    hwnd,
                    after,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
                );
                after = hwnd;
            }
        }
    }
}

pub fn modern_image(data: &[u8]) -> Result<image::RgbaImage, &'static str> {
    use crate::images::{INVALID, convert_icc, validate};
    use ::windows::Win32::{Graphics::Imaging::*, System::Com::*};
    const CODEC: &str =
        "HEIF・AVIFを開けません。画像とWindowsのHEIF、HEVC、AV1の拡張機能を確認してください。";
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    // The COM objects are dropped before the apartment and the borrowed byte slice.
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .map_err(|_| CODEC)?;
        let _apartment = Apartment;
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)
                .map_err(|_| CODEC)?;
        let stream = factory.CreateStream().map_err(|_| CODEC)?;
        stream.InitializeFromMemory(data).map_err(|_| INVALID)?;
        let decoder = factory
            .CreateDecoderFromStream(&stream, ptr::null(), WICDecodeMetadataCacheOnDemand)
            .map_err(|_| CODEC)?;
        let frame = decoder.GetFrame(0).map_err(|_| CODEC)?;
        let (mut w, mut h) = (0, 0);
        frame.GetSize(&mut w, &mut h).map_err(|_| INVALID)?;
        validate(w, h)?;
        let source =
            WICConvertBitmapSource(&GUID_WICPixelFormat32bppRGBA, &frame).map_err(|_| CODEC)?;
        let mut image = image::RgbaImage::new(w, h);
        source
            .CopyPixels(ptr::null(), w * 4, image.as_mut())
            .map_err(|_| INVALID)?;
        let mut contexts = [factory.CreateColorContext().ok()];
        let mut n = 0;
        if contexts[0].is_some()
            && frame.GetColorContexts(&mut contexts, &mut n).is_ok()
            && n > 0
            && let Some(context) = &contexts[0]
        {
            let mut len = 0;
            if context.GetProfileBytes(&mut [], &mut len).is_ok() && (1..=4194304).contains(&len) {
                let mut profile = vec![0; len as usize];
                if context.GetProfileBytes(&mut profile, &mut len).is_ok() {
                    convert_icc(&mut image, &profile);
                }
            }
        }
        Ok(image)
    }
}
