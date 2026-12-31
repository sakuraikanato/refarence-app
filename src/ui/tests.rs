use super::*;
use crate::storage::SavedPicture;
use eframe::App;
use egui::{Context, FullOutput, RawInput, Rect, ViewportId, vec2};
use std::path::Path;

fn manager(ctx: &Context, viewer: &mut Viewer) -> FullOutput {
    let input = RawInput {
        screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(360., 480.))),
        ..Default::default()
    };
    let mut out = ctx.run_ui(input, |ui| {
        viewer.ui(ui, &mut eframe::Frame::_new_kittest())
    });
    out.textures_delta.clear();
    out
}

fn fixture(ctx: &Context, dir: &Path, state: Session) -> Viewer {
    ctx.set_embed_viewports(false);
    let instance = Instance::acquire_in(dir).unwrap().unwrap();
    let store = Store::open(dir.join("settings")).unwrap();
    let mut viewer = Viewer::new(ctx, instance, store, state, None, None);
    let screen = Screen {
        id: 1,
        size: [1920., 1080.],
        work_max: [1920., 1040.],
        scale: 1.,
        ..Default::default()
    };
    viewer.root = Some(screen.placement([50., 40.], [360., 480.], [0., 30.]));
    viewer.screen = Some(screen);
    viewer
}

fn drain(ctx: &Context, viewer: &mut Viewer) {
    while viewer.pictures.values().any(|p| p.loading) {
        let action = viewer
            .receive
            .recv_timeout(Duration::from_secs(20))
            .unwrap();
        viewer.handle(ctx, action);
    }
}

#[test]
fn four_windows_survive_tabs_failures_and_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let mut state = Session::default();
    for (n, ext) in ["png", "jpg", "png", "jpg"].iter().enumerate() {
        let path = dir.path().join(format!("sample{n}.{ext}"));
        image::RgbImage::from_pixel(1920, 1080, image::Rgb([30, n as u8 * 40, 180]))
            .save(&path)
            .unwrap();
        let id = state.workspace.add_window().unwrap();
        state.pictures.insert(
            id,
            SavedPicture {
                path: Some(path),
                order: n as u64,
                placement: None,
            },
        );
    }
    state.workspace.rename("人物");
    state.workspace.add_tab();
    state.workspace.select(0);
    let ctx = Context::default();
    let mut viewer = fixture(&ctx, dir.path(), state);
    let output = manager(&ctx, &mut viewer);
    assert_eq!(output.viewport_output.len(), 5);
    for (&viewport, out) in &output.viewport_output {
        if viewport != ViewportId::ROOT {
            assert_eq!(out.builder.inner_size, Some(vec2(400., 300.)));
            assert_eq!(out.builder.taskbar, Some(false));
            assert!(out.builder.position.is_some());
            assert!(out.viewport_ui_cb.is_some());
        }
    }
    drain(&ctx, &mut viewer);
    assert!(viewer.pictures.values().all(|p| p.texture.is_some()));
    let id = viewer.workspace.active().unwrap().windows[0];
    let before = viewer.pictures[&id].save();
    let path = before.path.clone().unwrap();
    viewer.handle(&ctx, Action::Open(id, dir.path().join("missing.png")));
    drain(&ctx, &mut viewer);
    assert!(viewer.pictures[&id].error.is_some());
    assert_eq!(viewer.pictures[&id].path.as_ref(), Some(&path));
    assert!(viewer.pictures[&id].texture.is_some());
    assert_eq!(viewer.pictures[&id].save().placement, before.placement);
    viewer.workspace.select(1);
    manager(&ctx, &mut viewer);
    assert!(viewer.pictures.values().all(|p| p.texture.is_none()));
    viewer.workspace.select(0);
    manager(&ctx, &mut viewer);
    drain(&ctx, &mut viewer);
    assert!(viewer.pictures.values().all(|p| p.texture.is_some()));
    assert!(viewer.save_session(true));
    drop(viewer);
    std::fs::remove_file(&path).unwrap();
    let mut store = Store::open(dir.path().join("settings")).unwrap();
    let (saved, notice) = store.load().unwrap();
    assert!(notice.is_none());
    assert_eq!(saved.workspace.active().unwrap().title(), "人物");
    assert_eq!(saved.pictures[&id].placement, before.placement);
    let ctx = Context::default();
    let mut restored = fixture(&ctx, dir.path(), saved);
    let output = manager(&ctx, &mut restored);
    assert!(
        output
            .viewport_output
            .contains_key(&ViewportId::from_hash_of(id))
    );
    drain(&ctx, &mut restored);
    assert!(restored.pictures[&id].error.is_some());
    assert_eq!(
        restored
            .pictures
            .values()
            .filter(|p| p.texture.is_some())
            .count(),
        3
    );
    restored.handle(&ctx, Action::Close(id));
    assert_eq!(restored.workspace.active().unwrap().windows.len(), 3);
}
