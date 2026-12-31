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

pub struct Candidate {
    pub key: Key,
    pub app: String,
    pub title: String,
    pub icon: Option<egui::ColorImage>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Closed,
    Minimized,
    Inactive,
    Foreground,
}

pub const PERMISSION_HELP: &str = "作業ウィンドウの識別にアクセシビリティ権限が必要です。「システム設定」→「プライバシーとセキュリティ」→「アクセシビリティ」で参考画像ビューアを許可して再起動してください。";
