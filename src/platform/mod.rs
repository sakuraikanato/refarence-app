#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

pub fn desktop_scale(native: Option<f32>) -> f32 {
    if cfg!(target_os = "windows") {
        native.unwrap_or(1.)
    } else {
        1.
    }
}
