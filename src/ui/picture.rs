use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
};

use super::canvas::{Canvas, Surface};
use crate::{
    images,
    layout::{Placement, Screen},
    platform,
    storage::SavedPicture,
    workspace::WindowId,
};
use egui::{Color32, ViewportBuilder, ViewportId};

pub enum Action {
    Raised(WindowId),
    Move(WindowId, usize),
    Pick(WindowId),
    Open(WindowId, PathBuf),
    Ready(WindowId, PathBuf, Result<images::Decoded, &'static str>),
    Close(WindowId),
}

pub struct Request {
    pub id: WindowId,
    pub path: PathBuf,
    pub limit: u32,
}

// Bound peak memory by decoding only one file at a time.
pub fn start_loader(ctx: egui::Context, actions: mpsc::Sender<Action>) -> mpsc::Sender<Request> {
    let (send, receive) = mpsc::channel::<Request>();
    std::thread::spawn(move || {
        for Request { id, path, limit } in receive {
            let pixels = std::panic::catch_unwind(|| images::decode(&path, limit))
                .unwrap_or(Err(images::INVALID));
            if actions.send(Action::Ready(id, path, pixels)).is_err() {
                break;
            }
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    });
    send
}

#[derive(Default)]
pub struct Picture {
    pub order: u64,
    pub path: Option<PathBuf>,
    pub failed_path: Option<PathBuf>,
    pub texture: Option<Arc<Surface>>,
    pub loading: bool,
    pub error: Option<&'static str>,
    canvas: Arc<Mutex<Canvas>>,
}

impl Picture {
    pub fn restore(saved: SavedPicture) -> Self {
        let picture = Self {
            path: saved.path,
            order: saved.order,
            ..Self::default()
        };
        picture.canvas.lock().unwrap().placement = saved.placement;
        picture
    }
    pub fn save(&self) -> SavedPicture {
        SavedPicture {
            path: self.path.clone(),
            placement: self.canvas.lock().unwrap().placement,
            order: self.order,
        }
    }
    pub fn title(&self) -> String {
        self.path
            .as_ref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || "画像未選択".into(),
                |name| name.to_string_lossy().into_owned(),
            )
    }

    pub fn unload(&mut self) {
        // A failed replacement is transient. Reload the last good file on reactivation.
        if self.texture.take().is_some() {
            self.error = None;
            self.failed_path = None;
        }
        self.canvas.lock().unwrap().clear_cache();
    }
    pub fn replace(&mut self, path: PathBuf, texture: Surface) {
        let keep_view = self.texture.is_none() && self.path.as_ref() == Some(&path);
        self.canvas.lock().unwrap().clear_cache();
        self.texture = Some(Arc::new(texture));
        self.path = Some(path);
        self.error = None;
        // Changing an image resets the view, never the native window geometry.
        if !keep_view {
            self.canvas.lock().unwrap().view = Default::default();
        }
    }

    pub fn show(
        &self,
        ctx: &egui::Context,
        id: WindowId,
        actions: mpsc::Sender<Action>,
        destinations: Vec<(usize, String)>,
        target: Option<(Screen, Placement)>,
        level: egui::WindowLevel,
    ) {
        let mut builder = ViewportBuilder::default()
            .with_title(self.title())
            .with_taskbar(false)
            .with_window_level(level)
            .with_min_inner_size([160., 120.])
            .with_minimize_button(false)
            .with_maximize_button(false)
            .with_active(false);
        {
            let mut canvas = self.canvas.lock().unwrap();
            if let Some((screen, initial)) = target {
                let placement = canvas.placement.unwrap_or(initial).restore(screen, false);
                canvas.placement = Some(placement);
                canvas.size = Some(placement.size.into());
                builder = builder
                    .with_position(placement.position(screen))
                    .with_max_inner_size(screen.max_inner());
            }
            builder = builder.with_inner_size(canvas.size.unwrap_or(egui::vec2(400., 300.)));
        }
        let texture = self.texture.clone();
        let canvas = self.canvas.clone();
        let loading = self.loading;
        let error = self.error;
        let retry = self.failed_path.clone().or_else(|| self.path.clone());
        ctx.show_viewport_deferred(ViewportId::from_hash_of(id), builder, move |ui, _| {
            let root_ctx = ui.ctx().clone();
            let notify = |action| {
                let _ = actions.send(action);
                root_ctx.request_repaint_of(ViewportId::ROOT);
            };
            if ui.input(|i| i.viewport().close_requested()) {
                notify(Action::Close(id));
                return;
            }
            let info = ui.input(|i| i.viewport().clone());
            {
                let mut c = canvas.lock().unwrap();
                let focused = info.focused.unwrap_or(false);
                if focused && !c.focused {
                    notify(Action::Raised(id));
                }
                c.focused = focused;
                if let (Some((screen, _)), Some(outer), Some(inner)) =
                    (target, info.outer_rect, info.inner_rect)
                    && inner.is_positive()
                    && info.minimized != Some(true)
                {
                    let scale = platform::desktop_scale(info.native_pixels_per_point);
                    if platform::dragging() {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_millis(90));
                    } else if screen.contains((outer.center() * scale).into()) {
                        let measured = screen.observe(
                            (outer.min * scale).into(),
                            inner.size().into(),
                            outer.size().into(),
                        );
                        let fitted = measured.restore(screen, false);
                        c.size = Some(fitted.size.into());
                        c.placement = Some(fitted);
                        if measured != fitted {
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                                    fitted.position(screen).into(),
                                ));
                            if measured.size != fitted.size {
                                ui.ctx().send_viewport_cmd(egui::ViewportCommand::InnerSize(
                                    fitted.size.into(),
                                ));
                            }
                        }
                    } else if let Some(p) = c.placement {
                        let pos = p.position(screen).map(|v| v * screen.scale / scale);
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos.into()));
                        ui.ctx()
                            .send_viewport_cmd(egui::ViewportCommand::InnerSize(p.size.into()));
                    }
                }
            }
            if !loading
                && let Some(path) = ui.input(|i| match i.raw.dropped_files.as_slice() {
                    [f] => Some(f.path().to_owned()),
                    _ => None,
                })
            {
                notify(Action::Open(id, path));
            }
            egui::Panel::top("picture_controls").show(ui, |ui| {
                ui.horizontal(|ui| {
                    if texture.is_some()
                        && ui
                            .add_enabled(!loading, egui::Button::new("画像を変更"))
                            .clicked()
                    {
                        notify(Action::Pick(id));
                    }
                    ui.menu_button("操作", |ui| {
                        if let Some(path) = &retry
                            && ui
                                .add_enabled(!loading, egui::Button::new("再読み込み"))
                                .clicked()
                        {
                            notify(Action::Open(id, path.clone()));
                            ui.close();
                        }
                        ui.menu_button("別のタブへ移動", |ui| {
                            if destinations.is_empty() {
                                ui.label("先にタブを追加してください。");
                            }
                            for (index, name) in &destinations {
                                if ui.button(format!("{}. {name}", index + 1)).clicked() {
                                    notify(Action::Move(id, *index));
                                    ui.close();
                                }
                            }
                        });
                    });
                });
            });
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(Color32::from_gray(114)))
                .show(ui, |ui| {
                    if let Some(image) = &texture {
                        canvas.lock().unwrap().draw(ui, image);
                    } else {
                        ui.vertical_centered(|ui| {
                            ui.add_space((ui.available_height() * 0.5 - 36.).max(0.));
                            if ui
                                .add_enabled(
                                    !loading,
                                    egui::Button::new("画像を選ぶ").min_size(egui::vec2(124., 34.)),
                                )
                                .clicked()
                            {
                                notify(Action::Pick(id));
                            }
                            ui.label(
                                egui::RichText::new("または画像をドロップ").color(Color32::WHITE),
                            );
                        });
                    }
                });
            if error.is_some() || loading {
                egui::Area::new(ui.scope_id().with("notice"))
                    .anchor(egui::Align2::CENTER_BOTTOM, [0., -6.])
                    .show(ui.ctx(), |ui| {
                        egui::Frame::popup(ui.style().as_ref()).show(ui, |ui| {
                            ui.set_max_width(240.);
                            ui.label(error.unwrap_or("読み込み中…"));
                            if error.is_some() {
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button("画像を選び直す").clicked() {
                                        notify(Action::Pick(id));
                                    }
                                    if let Some(path) = &retry
                                        && ui.button("再読み込み").clicked()
                                    {
                                        notify(Action::Open(id, path.clone()));
                                    }
                                });
                            }
                        });
                    });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacing_an_image_keeps_native_size_but_resets_zoom() {
        let ctx = egui::Context::default();
        let mut picture = Picture::default();
        let size = egui::vec2(540., 320.);
        picture.canvas.lock().unwrap().size = Some(size);
        for resolution in [[100, 25], [25, 100]] {
            let texture = Surface::upload(
                &ctx,
                images::Decoded {
                    resolution,
                    preview: egui::ColorImage::filled([1, 1], Color32::WHITE),
                    tiles: vec![],
                    vector: None,
                },
            );
            picture.replace("test.png".into(), texture);
            let mut canvas = picture.canvas.lock().unwrap();
            assert_eq!(canvas.size, Some(size));
            assert_eq!(canvas.view.scale([100., 100.], [100., 100.]), 1.);
            canvas.view.zoom(1., 2., [0., 0.]);
        }
    }
}
