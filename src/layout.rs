//! Display origins use desktop coordinates. Offsets and sizes use local logical points.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Screen {
    pub id: u64,
    pub origin: [f32; 2],
    pub size: [f32; 2],
    pub work_min: [f32; 2],
    pub work_max: [f32; 2],
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub struct Placement {
    pub display: u64,
    screen: [f32; 2],
    offset: [f32; 2],
    relative: [f32; 2],
    pub size: [f32; 2],
    border: [f32; 2],
}

impl Placement {
    pub fn valid(&self) -> bool {
        self.size
            .iter()
            .chain(&self.screen)
            .all(|&n| (1.0..=100_000.).contains(&n))
            && self.border.iter().all(|&n| (0.0..=500.).contains(&n))
            && self
                .offset
                .iter()
                .chain(&self.relative)
                .all(|n| n.is_finite())
    }

    pub fn restore(self, screen: Screen, root: bool) -> Self {
        let mut size = if root { [360., 480.] } else { self.size };
        let mut offset = self.offset;
        for i in 0..2 {
            if self.screen != screen.size {
                offset[i] = (self.relative[i] * screen.size[i]).round();
            }
            let end = screen.work_max[i] - self.border[i];
            if !root {
                size[i] = size[i].clamp(
                    [160., 120.][i],
                    (end - screen.work_min[i]).max([160., 120.][i]),
                );
            }
            offset[i] =
                offset[i].clamp(screen.work_min[i], (end - size[i]).max(screen.work_min[i]));
        }
        screen.placement(offset, size, self.border)
    }

    pub fn position(&self, screen: Screen) -> [f32; 2] {
        std::array::from_fn(|i| screen.origin[i] / screen.scale + self.offset[i])
    }

    pub fn next(&self, screen: Screen, index: usize) -> Self {
        let shift = 24. * (index % 12) as f32;
        let right = self.offset[0] + self.size[0] + 16.;
        let x = if right + 400. <= screen.work_max[0] {
            right
        } else {
            self.offset[0] - 416.
        };
        screen
            .placement([x + shift, self.offset[1] + shift], [400., 300.], [0., 32.])
            .restore(screen, false)
    }
}

impl Screen {
    pub fn placement(self, offset: [f32; 2], size: [f32; 2], border: [f32; 2]) -> Placement {
        Placement {
            display: self.id,
            screen: self.size,
            offset,
            size,
            border,
            relative: std::array::from_fn(|i| offset[i] / self.size[i]),
        }
    }

    pub fn observe(self, top_left: [f32; 2], size: [f32; 2], outer: [f32; 2]) -> Placement {
        self.placement(
            std::array::from_fn(|i| (top_left[i] - self.origin[i]) / self.scale),
            size,
            std::array::from_fn(|i| (outer[i] - size[i]).clamp(0., 500.)),
        )
    }

    pub fn max_inner(self) -> [f32; 2] {
        std::array::from_fn(|i| {
            (self.work_max[i] - self.work_min[i] - [0., 32.][i]).max([160., 120.][i])
        })
    }

    pub fn contains(&self, point: [f32; 2]) -> bool {
        (0..2).all(|i| {
            point[i] > self.origin[i] && point[i] < self.origin[i] + self.size[i] * self.scale
        })
    }
}

// The first display is the primary one. Keep the last display on seams and in gaps.
pub fn choose(screens: &[Screen], previous: Option<u64>, center: [f32; 2]) -> Option<Screen> {
    let last = screens.iter().find(|s| Some(s.id) == previous);
    if previous.is_some() && last.is_none() {
        return screens.first().copied();
    }
    screens
        .iter()
        .find(|s| s.contains(center))
        .or(last)
        .or(screens.first())
        .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(id: u64, x: f32, width: f32) -> Screen {
        Screen {
            id,
            origin: [x, 0.],
            size: [width, 1080.],
            work_min: [0., 24.],
            work_max: [width, 1040.],
            scale: 1.,
        }
    }
    #[test]
    fn center_controls_following_until_disconnect() {
        let a = screen(1, 0., 1920.);
        let b = screen(2, -1600., 1600.);
        let screens = [a, b];
        assert_eq!(choose(&screens, Some(2), [0., 99.]), Some(b));
        assert_eq!(choose(&screens, Some(2), [50., 99.]), Some(a));
        assert_eq!(choose(&screens, Some(2), [50., 1200.]), Some(b));
        assert_eq!(choose(&[a], Some(2), [-500., 99.]), Some(a));
    }
    #[test]
    fn restores_absolute_relative_and_clamps_to_work_area() {
        let a = screen(1, 0., 1920.);
        let p = a.placement([960., 200.], [400., 300.], [0., 30.]);
        assert_eq!(p.restore(a, false), p);
        let b = screen(2, -1200., 1200.);
        assert_eq!(p.restore(b, false).position(b), [-600., 200.]);
        let huge = a
            .placement([300., -90.], [2400., 2000.], [0., 30.])
            .restore(b, false);
        assert_eq!(huge.size, [1200., 986.]);
        assert_eq!(huge.offset, [0., 24.]);
        let retina = Screen { scale: 2., ..b };
        assert_eq!(p.restore(retina, false).position(retina), [0., 200.]);
    }
}
