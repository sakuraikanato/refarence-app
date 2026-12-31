use crate::{
    images::{Decoded, Vector},
    transform::View,
};
use egui::{Color32, Rect, TextureHandle, Ui, Vec2, pos2, vec2};
use std::sync::Arc;

pub struct Surface {
    pub preview: TextureHandle,
    size: Vec2,
    tiles: Vec<(Vec2, TextureHandle)>,
    vector: Option<Arc<Vector>>,
}

impl Surface {
    pub fn upload(ctx: &egui::Context, decoded: Decoded) -> Self {
        let options = egui::TextureOptions {
            magnification: egui::TextureFilter::Nearest,
            ..egui::TextureOptions::LINEAR
        };
        Self {
            size: decoded.resolution.map(|x| x as f32).into(),
            preview: ctx.load_texture("thumbnail", decoded.preview, egui::TextureOptions::LINEAR),
            tiles: decoded
                .tiles
                .into_iter()
                .map(|(xy, img)| {
                    (
                        Vec2::from(xy.map(|n| n as f32)),
                        ctx.load_texture("image", img, options),
                    )
                })
                .collect(),
            vector: decoded.vector,
        }
    }
}

struct VectorCache {
    key: (Rect, Rect, f32),
    texture: TextureHandle,
}

#[derive(Default)]
pub struct Canvas {
    pub placement: Option<crate::layout::Placement>,
    pub focused: bool,
    pub size: Option<Vec2>,
    pub view: View,
    cache: Option<VectorCache>,
}

impl Canvas {
    pub fn clear_cache(&mut self) {
        self.cache = None;
    }
    pub fn draw(&mut self, ui: &mut Ui, texture: &Surface) {
        let frame = ui.available_rect_before_wrap();
        let response = ui.allocate_rect(frame, egui::Sense::click_and_drag());
        let mut scale = self.view.scale(frame.size().into(), texture.size.into());
        if response.double_clicked() {
            self.view = View::default();
            scale = self.view.scale(frame.size().into(), texture.size.into());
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
            scale = self.view.scale(frame.size().into(), texture.size.into());
        }
        let size = texture.size * scale;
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
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        for (origin, tile) in &texture.tiles {
            let dst =
                Rect::from_min_size(rect.min + *origin * scale, tile.resolution_vec2() * scale);
            if dst.intersects(frame) {
                painter.image(tile.id(), dst, uv, Color32::WHITE);
            }
        }
        if let Some(vector) = &texture.vector
            && visible.is_positive()
        {
            let ppp = ui
                .ctx()
                .pixels_per_point()
                .min(ui.input(|i| i.max_texture_side) as f32 / visible.size().max_elem());
            let key = (rect, visible, ppp);
            if self.cache.as_ref().is_none_or(|c| c.key != key) {
                let size = (visible.size() * ppp).ceil();
                self.cache = vector
                    .render(
                        [size.x as u32, size.y as u32],
                        scale * ppp,
                        ((rect.min - visible.min) * ppp).into(),
                    )
                    .map(|pixels| VectorCache {
                        key,
                        texture: ui
                            .ctx()
                            .load_texture("svg", pixels, egui::TextureOptions::LINEAR),
                    });
            }
            if let Some(c) = &self.cache {
                painter.image(c.texture.id(), visible, uv, Color32::WHITE);
            }
        }
    }
}
