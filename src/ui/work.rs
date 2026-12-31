//! A single per-process selection, deliberately independent of the tab model.
use crate::platform::{self, Candidate, Key, State};
use egui::{Context, TextureHandle, Ui};
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

#[derive(Default, Debug, PartialEq)]
struct Pin {
    active: bool,
}
impl Pin {
    fn update(&mut self, status: Option<State>, minimized: bool) -> bool {
        let next = !minimized && status == Some(State::Foreground);
        let changed = next != self.active;
        self.active = next;
        changed
    }
}

#[derive(Clone)]
struct Choice {
    key: Key,
    label: String,
    icon: Option<TextureHandle>,
}
impl Choice {
    fn icon(&self, ui: &mut Ui) {
        if let Some(icon) = &self.icon {
            ui.add(egui::Image::new(icon).fit_to_exact_size(egui::vec2(20., 20.)));
        } else {
            ui.label("▣");
        }
    }
}

pub struct Work {
    incoming: mpsc::Receiver<Vec<Candidate>>,
    choices: Vec<Choice>,
    selected: Option<Choice>,
    next_poll: Instant,
    last: Option<State>,
    pin: Pin,
    ready: bool,
}

impl Work {
    pub fn new(ctx: &Context) -> Self {
        let (send, incoming) = mpsc::channel();
        let ctx = ctx.clone();
        // Enumerating other processes can be slow. Only query the selected window on the hot path.
        std::thread::spawn(move || {
            // Unit tests render isolated viewports without querying the user's desktop.
            if cfg!(test) {
                return;
            }
            loop {
                let start = Instant::now();
                if send.send(platform::candidates()).is_err() {
                    break;
                }
                ctx.request_repaint_of(egui::ViewportId::ROOT);
                std::thread::sleep(Duration::from_secs(10).saturating_sub(start.elapsed()));
            }
        });
        Self {
            incoming,
            choices: vec![],
            selected: None,
            next_poll: Instant::now(),
            last: None,
            pin: Pin::default(),
            ready: false,
        }
    }

    pub fn clear(&mut self) {
        self.selected = None;
        self.last = None;
    }
    pub fn level(&self) -> egui::WindowLevel {
        if self.pin.active {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        }
    }
    pub fn poll(&mut self, ctx: &Context, minimized: bool) -> bool {
        while let Ok(items) = self.incoming.try_recv() {
            self.ready = true;
            self.choices = items
                .into_iter()
                .map(|c| Choice {
                    key: c.key,
                    label: format!("{} ─ {}", c.app, c.title),
                    icon: c
                        .icon
                        .map(|i| ctx.load_texture("work-icon", i, egui::TextureOptions::LINEAR)),
                })
                .collect();
            if let Some(s) = &mut self.selected
                && let Some(updated) = self.choices.iter().find(|c| c.key == s.key)
            {
                *s = updated.clone();
            }
        }
        if let Some(selected) = &self.selected {
            let now = Instant::now();
            if now >= self.next_poll {
                self.next_poll = now + Duration::from_millis(85);
                let state = platform::state(&selected.key);
                if state == State::Closed {
                    self.choices.retain(|c| c.key != selected.key);
                    self.clear();
                } else {
                    self.last = Some(state);
                }
            }
            ctx.request_repaint_after(self.next_poll.saturating_duration_since(now));
        }
        self.pin.update(self.last, minimized)
    }
    pub fn show(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong("作業ウィンドウ");
            ui.weak(if self.pin.active {
                "最前面に表示中"
            } else if self.last == Some(State::Minimized) {
                "最小化中"
            } else {
                "任意"
            });
        });
        if let Some(selected) = &self.selected {
            let clear = ui
                .horizontal(|ui| {
                    selected.icon(ui);
                    ui.add_sized([205., 22.], egui::Label::new(&selected.label).truncate())
                        .on_hover_text(&selected.label);
                    ui.button("削除")
                        .on_hover_text("作業ウィンドウの選択を解除")
                        .clicked()
                })
                .inner;
            if clear {
                self.clear();
                ui.ctx().request_repaint();
            }
        } else {
            egui::ComboBox::from_id_salt("work-window")
                .width(ui.available_width())
                .height(200.)
                .selected_text(if self.ready {
                    "作業ウィンドウを選択"
                } else {
                    "ウィンドウを検索中…"
                })
                .show_ui(ui, |ui| {
                    if self.choices.is_empty() {
                        ui.weak("候補がありません。10秒ごとに更新します。");
                    }
                    for (i, c) in self.choices.iter().enumerate() {
                        let clicked = ui
                            .push_id(i, |ui| {
                                ui.horizontal(|ui| {
                                    c.icon(ui);
                                    ui.add_sized(
                                        [242., 26.],
                                        egui::Button::selectable(false, &c.label).truncate(),
                                    )
                                    .on_hover_text(&c.label)
                                    .clicked()
                                })
                                .inner
                            })
                            .inner;
                        if clicked {
                            let status = platform::state(&c.key);
                            if status != State::Closed {
                                self.selected = Some(c.clone());
                                self.last = Some(status);
                                self.next_poll = Instant::now();
                            }
                            ui.close();
                            ui.ctx().request_repaint();
                        }
                    }
                });
        }
        ui.separator();
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_only_the_exact_foreground_and_never_unhides_minimized_viewer() {
        let mut pin = Pin::default();
        assert!(!pin.update(None, false));
        for inactive in [
            Some(State::Minimized),
            Some(State::Inactive),
            Some(State::Closed),
            None,
        ] {
            assert!(pin.update(Some(State::Foreground), false));
            assert!(pin.active);
            assert!(!pin.update(Some(State::Foreground), false));
            assert!(pin.update(inactive, false));
            assert!(!pin.active);
        }
        assert!(!pin.update(Some(State::Foreground), true));
        assert!(pin.update(Some(State::Foreground), false));
        assert!(pin.update(Some(State::Foreground), true));
    }
}
