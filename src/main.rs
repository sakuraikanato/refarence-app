#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod images;
mod layout;
mod platform;
mod storage;
mod transform;
mod ui;
mod update;
mod workspace;

pub const VERSION: &str = match option_env!("RELEASE_VERSION") {
    Some(s) => s,
    None => env!("CARGO_PKG_VERSION"),
};

fn alert(message: &str) {
    rfd::MessageDialog::new()
        .set_title("参考画像ビューア")
        .set_level(rfd::MessageLevel::Error)
        .set_description(message)
        .show();
}

fn main() {
    if let Err(error) = start() {
        alert(error);
    }
}

fn start() -> Result<(), &'static str> {
    if update::startup()? {
        return Ok(());
    }
    let denied = "設定フォルダーにアクセスできません。アプリをユーザー専用のフォルダーに移動し、読み書きを許可して再起動してください。";
    let Some(instance) = storage::Instance::acquire().map_err(|_| denied)? else {
        return Ok(());
    };
    if !platform::permitted() {
        return Err(platform::PERMISSION_HELP);
    }
    let exe = std::env::current_exe().map_err(|_| denied)?;
    let dir = storage::install_dir(&exe).join(storage::SETTINGS);
    let mut store = storage::Store::open(dir).map_err(|_| denied)?;
    if update::recover(&store.dir)? {
        return Ok(());
    }
    let mode = std::env::args_os().nth(1).unwrap_or_default();
    let trial = mode == "--trial-update";
    let failed = mode == "--update-failed";
    let prompt = if trial || failed {
        None
    } else {
        update::Prompt::new(&store)
    };
    let (mut state, mut notice) = store.load().map_err(|_| denied)?;
    if trial && notice.is_some() {
        return Ok(());
    }
    if failed {
        store.log("update", "rollback");
        notice = Some(
            "更新できなかったため元のバージョンに戻しました。空き容量と権限を確認してください。"
                .into(),
        );
    }
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([360.0, 480.0])
        .with_resizable(false)
        .with_maximize_button(false);
    let screens = platform::screens();
    if let Some(root) = state.root
        && let Some(&screen) = screens
            .iter()
            .find(|s| s.id == root.display)
            .or(screens.first())
    {
        let restored = root.restore(screen, true);
        viewport = viewport.with_position(restored.position(screen));
        state.root = Some(restored);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        "参考画像ビューア",
        options,
        Box::new(move |cc| {
            Ok(Box::new(ui::Viewer::new(
                &cc.egui_ctx,
                instance,
                store,
                state,
                notice,
                prompt,
            )))
        }),
    )
    .map_err(|_| "画面を初期化できません。グラフィックス環境を確認して再起動してください。")
}
