mod canvas;
mod picture;
mod work;

use crate::{
    images,
    layout::{self, Placement, Screen},
    platform,
    storage::{Instance, Session, Store},
    workspace::{MAX_TABS, MAX_WINDOWS, WindowId, Workspace},
};
use canvas::Surface;
use egui::{Color32, RichText, Ui};
use picture::{Action, Picture, Request};
use std::{
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};

pub struct Viewer {
    prompt: Option<crate::update::Prompt>,
    first_frame: bool,
    erase_on_exit: bool,
    work: work::Work,
    focused: bool,
    instance: Instance,
    store: Store,
    last_save: Instant,
    root: Option<Placement>,
    screen: Option<Screen>,
    minimized: bool,
    order: u64,
    workspace: Workspace,
    pictures: HashMap<WindowId, Picture>,
    actions: mpsc::Sender<Action>,
    receive: mpsc::Receiver<Action>,
    loader: mpsc::Sender<Request>,
    edit_name: Option<String>,
    confirm_delete: bool,
    notice: Option<String>,
}

impl Viewer {
    pub fn new(
        ctx: &egui::Context,
        instance: Instance,
        store: Store,
        state: Session,
        notice: Option<String>,
        prompt: Option<crate::update::Prompt>,
    ) -> Self {
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let (actions, receive) = mpsc::channel();
        Self {
            prompt,
            first_frame: true,
            erase_on_exit: false,
            work: work::Work::new(ctx),
            focused: false,
            loader: picture::start_loader(ctx.clone(), actions.clone()),
            instance,
            store,
            last_save: Instant::now(),
            root: state.root,
            screen: None,
            minimized: false,
            workspace: state.workspace,
            order: state.pictures.values().map(|p| p.order).max().unwrap_or(0),
            pictures: state
                .pictures
                .into_iter()
                .map(|(id, p)| (id, Picture::restore(p)))
                .collect(),
            actions,
            receive,
            edit_name: None,
            confirm_delete: false,
            notice,
        }
    }

    fn save_session(&mut self, closing: bool) -> bool {
        self.last_save = Instant::now();
        let state = Session {
            workspace: self.workspace.clone(),
            root: self.root,
            pictures: self
                .pictures
                .iter()
                .map(|(id, p)| (*id, p.save()))
                .collect(),
            ..Session::default()
        };
        loop {
            let Err(error) = self.store.save(&state) else {
                return true;
            };
            self.store.log("settings", "write_failed");
            let message =
                "設定を保存できません。空き容量とフォルダーの書き込み権限を確認してください。";
            if error.kind() == std::io::ErrorKind::PermissionDenied {
                crate::alert(message);
                std::process::exit(1);
            }
            if !closing {
                self.notice = Some(format!("{message} 次回の自動保存で再試行します。"));
                return false;
            }
            use rfd::{MessageButtons, MessageDialog, MessageDialogResult as Reply};
            let answer = MessageDialog::new()
                .set_title("終了前の保存")
                .set_description(if cfg!(target_os = "windows") {
                    format!("{message}\n「はい」で再試行、「いいえ」で保存せず終了します。")
                } else {
                    message.to_owned()
                })
                .set_buttons(MessageButtons::YesNoCancelCustom(
                    "再試行".into(),
                    "保存せず終了".into(),
                    "キャンセル".into(),
                ))
                .show();
            match answer {
                Reply::Yes => continue,
                Reply::Custom(s) if s == "再試行" => continue,
                Reply::No => return true,
                Reply::Custom(s) if s == "保存せず終了" => return true,
                _ => return false,
            }
        }
    }

    fn track_root(&mut self, ctx: &egui::Context, info: &egui::ViewportInfo) {
        let Some(outer) = info.outer_rect.filter(|r| r.is_positive()) else {
            return;
        };
        let screens = platform::screens();
        let scale = platform::desktop_scale(info.native_pixels_per_point);
        let last = self.root.map(|p| p.display);
        let Some(screen) = layout::choose(&screens, last, (outer.center() * scale).into()) else {
            return;
        };
        let removed = last.is_some_and(|id| !screens.iter().any(|s| s.id == id));
        let border = outer.size() - egui::vec2(360., 480.);
        let observed = screen.observe(
            (outer.min * scale).into(),
            [360., 480.],
            outer.size().into(),
        );
        let p = if removed {
            screen
                .placement(
                    [(screen.size[0] - 360.) / 2., (screen.size[1] - 480.) / 2.],
                    [360., 480.],
                    border.max(egui::Vec2::ZERO).into(),
                )
                .restore(screen, true)
        } else if self.screen.is_none() && self.root.is_some() {
            let original = self.root.unwrap();
            let target = screens
                .iter()
                .find(|s| s.id == original.display)
                .copied()
                .unwrap_or(screen);
            self.screen = Some(target);
            let restored = original.restore(target, true);
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                restored
                    .position(target)
                    .map(|n| n * target.scale / scale)
                    .into(),
            ));
            self.root = Some(restored);
            return;
        } else {
            observed
        };
        if removed {
            ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(
                p.position(screen).map(|n| n * screen.scale / scale).into(),
            ));
        }
        self.screen = Some(screen);
        self.root = Some(p);
    }

    fn reset_session(&mut self, ctx: &egui::Context) {
        if rfd::MessageDialog::new()
            .set_title("設定を初期化しますか？")
            .set_description("タブと画像の参照、配置、バックアップを削除します。元画像は残ります。")
            .set_buttons(rfd::MessageButtons::OkCancel)
            .show()
            != rfd::MessageDialogResult::Ok
        {
            return;
        }
        if self.store.reset().is_err() {
            self.notice = Some("初期化できません。設定の書き込み権限を確認してください。".into());
            return;
        }
        self.work.clear();
        self.workspace = Workspace::default();
        self.pictures.clear();
        self.edit_name = None;
        self.notice = None;
        let (actions, receive) = mpsc::channel();
        self.loader = picture::start_loader(ctx.clone(), actions.clone());
        self.actions = actions;
        self.receive = receive;
    }

    fn handle(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Raised(id) => {
                platform::raise_group();
                if let Some(p) = self.pictures.get_mut(&id) {
                    self.order += 1;
                    p.order = self.order;
                }
            }
            Action::Move(id, to) => {
                if let Err(message) = self.workspace.move_window(id, to) {
                    self.notice = Some(message.into());
                }
            }
            Action::Pick(id) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("画像", images::EXTENSIONS)
                    .pick_file()
                {
                    self.handle(ctx, Action::Open(id, path));
                }
            }
            Action::Open(id, path) => {
                if let Some(picture) = self.pictures.get_mut(&id)
                    && !picture.loading
                {
                    picture.failed_path = None;
                    picture.error = None;
                    let limit = ctx.input(|input| input.max_texture_side as u32);
                    picture.loading = self.loader.send(Request { id, path, limit }).is_ok();
                    if !picture.loading {
                        picture.error =
                            Some("読み込み処理が停止しました。アプリを再起動してください。");
                    }
                }
            }
            Action::Ready(id, path, result) => {
                // A window can close while its image is being decoded.
                if let Some(picture) = self.pictures.get_mut(&id) {
                    picture.loading = false;
                    match result {
                        Ok(image) => {
                            let texture = Surface::upload(ctx, image);
                            picture.replace(path, texture);
                        }
                        Err(error) => {
                            self.store.log("image", "decode_failed");
                            picture.failed_path = Some(path);
                            picture.error = Some(error);
                        }
                    }
                    ctx.request_repaint_of(egui::ViewportId::from_hash_of(id));
                }
            }
            Action::Close(id) => {
                self.pictures.remove(&id);
                self.workspace.close_window(id);
            }
        }
    }

    fn tabs(&mut self, ui: &mut Ui) {
        let mut select = None;
        let mut reorder = None;
        ui.horizontal(|ui| {
            let width = ui.available_width();
            egui::ScrollArea::horizontal()
                .max_width(width - 44.)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for (index, tab) in self.workspace.tabs().iter().enumerate() {
                            let active = self.workspace.active_index() == index;
                            let response = ui
                                .add(
                                    egui::Button::selectable(active, tab.title())
                                        .sense(egui::Sense::click_and_drag()),
                                )
                                .on_hover_text("ドラッグで並べ替え");
                            response.dnd_set_drag_payload(index);
                            if response.dnd_hover_payload::<usize>().is_some() {
                                ui.painter().hline(
                                    response.rect.x_range(),
                                    response.rect.bottom(),
                                    (2., Color32::from_rgb(24, 170, 151)),
                                );
                            }
                            if let Some(from) = response.dnd_release_payload::<usize>() {
                                reorder = Some((*from, index));
                            }
                            if response.clicked() {
                                select = Some(index);
                            }
                        }
                    });
                });
            if ui
                .add_enabled(
                    self.workspace.tabs().len() < MAX_TABS,
                    egui::Button::new("＋"),
                )
                .on_disabled_hover_text("タブは20個までです。")
                .on_hover_text("タブを追加")
                .clicked()
            {
                self.workspace.add_tab();
                self.edit_name = None;
            }
        });
        if let Some((from, to)) = reorder {
            self.workspace.reorder(from, to);
        }
        if let Some(index) = select {
            self.workspace.select(index);
            self.edit_name = None;
        }
        let Some(tab) = self.workspace.active() else {
            return;
        };
        if let Some(name) = &mut self.edit_name {
            let mut done = false;
            ui.horizontal(|ui| {
                let response = ui.add(
                    egui::TextEdit::singleline(name)
                        .char_limit(32)
                        .desired_width(210.),
                );
                if ui.button("保存").clicked()
                    || (response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    self.workspace.rename(name);
                    done = true;
                }
                done |= ui.button("取消").clicked();
            });
            if done {
                self.edit_name = None;
            }
        } else {
            ui.horizontal(|ui| {
                if ui.small_button("名前を変更").clicked() {
                    self.edit_name = Some(tab.name.clone());
                }
                if ui.small_button("タブを削除").clicked() {
                    self.confirm_delete = true;
                }
            });
        }
        if self.confirm_delete
            && let Some(tab) = self.workspace.active()
        {
            let response = egui::Modal::new(egui::Id::unique("delete_tab")).show(ui.ctx(), |ui| {
                ui.heading("タブを削除しますか？");
                ui.label(format!(
                    "{} の画像ウィンドウを{}枚閉じます。",
                    tab.title(),
                    tab.windows.len()
                ));
                ui.label("元の画像ファイルは残ります。");
                ui.horizontal(|ui| {
                    if ui.button("キャンセル").clicked() {
                        ui.close();
                    }
                    if ui.button("削除").clicked() {
                        ui.close();
                        return true;
                    }
                    false
                })
                .inner
            });
            if response.should_close() {
                self.confirm_delete = false;
            }
            if response.inner
                && let Some(tab) = self.workspace.remove_active()
            {
                for id in tab.windows {
                    self.pictures.remove(&id);
                }
            }
        }
    }

    fn manager(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
        ui.spacing_mut().button_padding = egui::vec2(9., 5.);
        ui.horizontal(|ui| {
            let version = crate::VERSION;
            ui.heading("参考画像")
                .on_hover_text(format!("参考画像ビューア v{version}"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("設定", |ui| {
                    ui.label(format!("バージョン {version}"));
                    if ui.button("設定を初期化").clicked() {
                        ui.close();
                        self.reset_session(ui.ctx());
                    }
                    if ui.button("設定とログを削除して終了").clicked() {
                        ui.close();
                        if rfd::MessageDialog::new().set_title("設定とログを削除しますか？")
                            .set_description("タブ、画像の参照、配置、バックアップ、ログを削除して終了します。元画像は残ります。")
                            .set_buttons(rfd::MessageButtons::OkCancel).show()==rfd::MessageDialogResult::Ok {
                            self.erase_on_exit=true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                });
                let count = self.workspace.active().map_or(0, |t| t.windows.len());
                ui.weak(format!("{count} / {MAX_WINDOWS} 枚"));
            });
        });
        if let Some(message) = self.notice.clone() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(ui.visuals().warn_fg_color, message);
                if ui.small_button("閉じる").clicked() {
                    self.notice = None;
                }
            });
        }
        self.work.show(ui);
        self.tabs(ui);
        ui.separator();
        let current = self
            .workspace
            .active()
            .map(|tab| tab.windows.clone())
            .unwrap_or_default();
        let enabled = current.len() < MAX_WINDOWS;
        let add =
            egui::Button::new(RichText::new("＋  画像ウィンドウを追加").color(Color32::WHITE))
                .fill(Color32::from_rgb(17, 113, 108))
                .corner_radius(6)
                .min_size(egui::vec2(ui.available_width(), 36.));
        if ui
            .add_enabled(enabled, add)
            .on_disabled_hover_text("1タブに追加できるのは16枚までです。")
            .clicked()
            && let Some(id) = self.workspace.add_window()
        {
            self.order += 1;
            self.pictures.insert(id, Picture::default());
            self.pictures.get_mut(&id).unwrap().order = self.order;
            ui.ctx().request_repaint();
        }
        if current.is_empty() {
            ui.vertical_centered(|ui| {
                ui.add_space(50.);
                ui.strong("参考画像を並べて表示");
                ui.label("ウィンドウを追加して画像を選びます。");
                ui.weak("各ウィンドウに画像をドロップすることもできます。");
            });
        }
        let mut action = None;
        for (index, id) in current.into_iter().enumerate() {
            let picture = &self.pictures[&id];
            ui.push_id(id, |ui| {
                ui.horizontal(|ui| {
                    ui.weak(format!("{:02}", index + 1));
                    if let Some(texture) = &picture.texture {
                        ui.add(
                            egui::Image::new(&texture.preview)
                                .fit_to_exact_size(egui::vec2(34., 34.))
                                .maintain_aspect_ratio(true),
                        );
                    }
                    let name = picture.title();
                    if ui
                        .add_sized(
                            [108., 30.],
                            egui::Label::new(&name)
                                .truncate()
                                .sense(egui::Sense::click()),
                        )
                        .on_hover_text(&name)
                        .clicked()
                    {
                        ui.ctx().send_viewport_cmd_to(
                            egui::ViewportId::from_hash_of(id),
                            egui::ViewportCommand::Focus,
                        );
                    }
                    let pick = if picture.path.is_some() {
                        "画像を変更"
                    } else {
                        "画像を選ぶ"
                    };
                    if ui
                        .add_enabled(!picture.loading, egui::Button::new(pick))
                        .clicked()
                    {
                        action = Some(Action::Pick(id));
                    }
                    if ui
                        .button("×")
                        .on_hover_text("このウィンドウを閉じる")
                        .clicked()
                    {
                        action = Some(Action::Close(id));
                    }
                });
                ui.separator();
            });
        }
        if let Some(action) = action {
            self.handle(ui.ctx(), action);
            ui.ctx().request_repaint();
        }
    }
}

impl eframe::App for Viewer {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if !platform::permitted() {
            self.store.log("work", "permission_lost");
            self.save_session(false);
            crate::alert(platform::PERMISSION_HELP);
            std::process::exit(1);
        }
        if self.prompt.is_some() {
            return;
        }
        let info = ctx.input(|i| i.viewport().clone());
        let minimized = info.minimized.unwrap_or(false);
        if minimized != self.minimized {
            self.minimized = minimized;
            if let Some(tab) = self.workspace.active() {
                for id in &tab.windows {
                    ctx.send_viewport_cmd_to(
                        egui::ViewportId::from_hash_of(id),
                        egui::ViewportCommand::Visible(!minimized),
                    );
                }
            }
        }
        if self.work.poll(ctx, minimized) {
            let level = self.work.level();
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
            if let Some(tab) = self.workspace.active() {
                for id in &tab.windows {
                    ctx.send_viewport_cmd_to(
                        egui::ViewportId::from_hash_of(id),
                        egui::ViewportCommand::WindowLevel(level),
                    );
                }
            }
        }
        if info.focused == Some(true) && !self.focused {
            platform::raise_group();
        }
        self.focused = info.focused.unwrap_or(false);
        if self.instance.activate() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        if !self.minimized {
            self.track_root(ctx, &info);
        }
        while let Ok(action) = self.receive.try_recv() {
            self.handle(ctx, action);
        }
        if info.close_requested() {
            if self.erase_on_exit {
                self.erase_on_exit = false;
                if self.store.erase().is_err() {
                    self.notice = Some(
                        "設定とログを削除できません。フォルダーの権限を確認してください。".into(),
                    );
                    ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                }
            } else if !self.save_session(true) {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            }
            return;
        }
        if self.last_save.elapsed() >= Duration::from_secs(60) {
            self.save_session(false);
        }
        ctx.request_repaint_after(Duration::from_millis(350));
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        if let Some(prompt) = &mut self.prompt {
            let status = egui::CentralPanel::default()
                .show(ui, |ui| prompt.show(ui, &self.store))
                .inner;
            if !matches!(status, Ok(true)) {
                self.prompt = None;
                if let Err(reason) = status {
                    self.store.log("update", "download_or_validation");
                    self.notice = Some(reason.to_owned());
                }
                ui.ctx().request_repaint();
            }
            return;
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::central_panel(ui.style()).inner_margin(16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| self.manager(ui));
            });
        if self.first_frame {
            self.first_frame = false;
            crate::update::confirm(&self.store.dir);
        }
        if self.minimized {
            return;
        }
        let mut active = self
            .workspace
            .active()
            .map(|t| t.windows.clone())
            .unwrap_or_default();
        let mut load = vec![];
        for (&id, p) in &mut self.pictures {
            if !active.contains(&id) {
                if p.texture.is_some() {
                    p.unload();
                }
            } else if p.texture.is_none()
                && !p.loading
                && p.error.is_none()
                && let Some(path) = &p.path
            {
                load.push(Action::Open(id, path.clone()));
            }
        }
        for action in load {
            self.handle(ui.ctx(), action);
        }
        if !active.is_empty() {
            let destinations: Vec<_> = self
                .workspace
                .tabs()
                .iter()
                .enumerate()
                .filter(|(index, _)| *index != self.workspace.active_index())
                .map(|(i, t)| (i, t.title()))
                .collect();
            active.sort_by_key(|id| self.pictures[id].order);
            for (index, id) in active.into_iter().enumerate() {
                let target = self
                    .screen
                    .zip(self.root)
                    .map(|(s, p)| (s, p.next(s, index)));
                self.pictures[&id].show(
                    ui.ctx(),
                    id,
                    self.actions.clone(),
                    destinations.clone(),
                    target,
                    self.work.level(),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests;
