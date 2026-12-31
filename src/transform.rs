//! Image-space transforms in logical window coordinates.

#[derive(Default, Clone, Copy)]
pub struct View {
    manual_scale: Option<f32>,
    offset: [f32; 2],
}

impl View {
    pub fn scale(&self, frame: [f32; 2], image: [f32; 2]) -> f32 {
        self.manual_scale
            .unwrap_or_else(|| (frame[0] / image[0]).min(frame[1] / image[1]))
    }

    pub fn offset(&self) -> [f32; 2] {
        self.offset
    }

    pub fn zoom(&mut self, current: f32, factor: f32, cursor_from_center: [f32; 2]) {
        if current <= 0.0 || factor == 1.0 {
            return;
        }
        let next = (current * factor).clamp(0.01, 32.0);
        // Preserve the image coordinate under the pointer, including at zoom limits.
        for (offset, cursor) in self.offset.iter_mut().zip(cursor_from_center) {
            *offset = cursor + (*offset - cursor) * next / current;
        }
        self.manual_scale = Some(next);
    }

    pub fn pan(&mut self, delta: [f32; 2], frame: [f32; 2], drawn: [f32; 2]) {
        for axis in 0..2 {
            let limit = ((frame[axis] + drawn[axis]) * 0.5 - 1.0).max(0.0);
            self.offset[axis] = (self.offset[axis] + delta[axis]).clamp(-limit, limit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_and_landscape_fit_the_same_window() {
        let view = View::default();
        assert_eq!(view.scale([400., 300.], [800., 200.]), 0.5);
        assert_eq!(view.scale([400., 300.], [200., 1200.]), 0.25);
    }

    #[test]
    fn zoom_keeps_cursor_anchor_after_pan_and_limits_movement() {
        let mut view = View::default();
        let frame = [400., 300.];
        view.pan([10., -10.], frame, frame);
        view.zoom(1., 2., [100., 40.]);
        assert_eq!(view.offset(), [-80., -60.]);
        assert_eq!(view.scale([600., 300.], frame), 2.);
        view.zoom(2., 100., [0., 0.]);
        assert_eq!(view.scale(frame, frame), 32.);
        view.pan([1e6, -1e6], frame, [800., 600.]);
        assert_eq!(view.offset(), [599., -449.]);
    }
}
