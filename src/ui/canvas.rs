use crate::transform::View;
use egui::{Color32, Rect, TextureHandle, Ui, Vec2, pos2, vec2};

#[derive(Default)]
pub struct Canvas {
    pub placement: Option<crate::layout::Placement>,
    pub focused: bool,
    pub size: Option<Vec2>,
    pub view: View,
}

impl Canvas {
    pub fn draw(&mut self, ui: &mut Ui, texture: &TextureHandle) {
        let frame = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(frame, egui::Sense::click_and_drag());
        let mut scale = self
            .view
            .scale(frame.size().into(), texture.resolution_vec2().into());
        if response.double_clicked() {
            self.view = View::default();
            scale = self
                .view
                .scale(frame.size().into(), texture.resolution_vec2().into());
        } else if let Some(pointer) = response.hover_pos() {
            let factor = ui.input(|input| {
                input.raw.events.iter().fold(1.0, |zoom, event| {
                    zoom * match event {
                        egui::Event::Zoom(z) => *z,
                        egui::Event::MouseWheel { unit, delta, .. } => {
                            let ticks = match unit {
                                egui::MouseWheelUnit::Point => delta.y / 40.0,
                                _ => delta.y,
                            };
                            1.1_f32.powf(ticks)
                        }
                        _ => 1.0,
                    }
                })
            });
            self.view
                .zoom(scale, factor, (pointer - frame.center()).into());
            scale = self
                .view
                .scale(frame.size().into(), texture.resolution_vec2().into());
        }
        let size = texture.resolution_vec2() * scale;
        self.view.pan(
            response.drag_delta().into(),
            frame.size().into(),
            size.into(),
        );
        let rect = Rect::from_center_size(frame.center() + Vec2::from(self.view.offset()), size);
        let painter = ui.painter_at(frame);
        let visible = rect.intersect(frame);
        let tile = 12.0;
        for y in 0..(visible.height() / tile).ceil() as i32 {
            for x in 0..(visible.width() / tile).ceil() as i32 {
                let origin = visible.min + vec2(x as f32, y as f32) * tile;
                let shade = if (x + y) % 2 == 0 { 174 } else { 196 };
                painter.rect_filled(
                    Rect::from_min_size(origin, Vec2::splat(tile)).intersect(visible),
                    0,
                    Color32::from_gray(shade),
                );
            }
        }
        painter.image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
}
