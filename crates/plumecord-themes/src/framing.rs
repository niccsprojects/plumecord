use crate::theme::ZOOM;

const STILL: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    pub zoom: f32,
    pub focus: (f32, f32),
}

impl Default for Framing {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            focus: (0.5, 0.5),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub size: (f32, f32),
    pub origin: (f32, f32),
}

const fn unit(value: f32) -> f32 {
    if value.is_nan() {
        0.5
    } else {
        value.clamp(0.0, 1.0)
    }
}

fn round(value: f32, steps: f32) -> f32 {
    (value * steps).round() / steps
}

impl Framing {
    #[must_use]
    pub fn settled(self) -> Self {
        let zoom = if self.zoom.is_nan() { 1.0 } else { self.zoom };
        Self {
            zoom: round(zoom.clamp(ZOOM.0, ZOOM.1), 100.0),
            focus: (
                round(unit(self.focus.0), 10_000.0),
                round(unit(self.focus.1), 10_000.0),
            ),
        }
    }

    #[must_use]
    pub fn place(self, image: (f32, f32), area: (f32, f32)) -> Placed {
        let framing = self.settled();
        let (width, height) = (image.0.max(1.0), image.1.max(1.0));
        let scale = (area.0 / width).max(area.1 / height) * framing.zoom;
        let size = (width * scale, height * scale);
        Placed {
            size,
            origin: (
                (area.0 - size.0) * framing.focus.0,
                (area.1 - size.1) * framing.focus.1,
            ),
        }
    }

    #[must_use]
    pub fn moved(self, image: (f32, f32), area: (f32, f32), by: (f32, f32)) -> Self {
        let placed = self.place(image, area);
        self.held(
            placed.size,
            area,
            (placed.origin.0 + by.0, placed.origin.1 + by.1),
        )
    }

    #[must_use]
    pub fn zoomed(self, image: (f32, f32), area: (f32, f32), zoom: f32, at: (f32, f32)) -> Self {
        let before = self.place(image, area);
        let next = Self { zoom, ..self }.settled();
        let after = next.place(image, area);
        let along =
            |at: f32, origin: f32, old: f32, new: f32| ((at - origin) / old).mul_add(-new, at);
        next.held(
            after.size,
            area,
            (
                along(at.0, before.origin.0, before.size.0, after.size.0),
                along(at.1, before.origin.1, before.size.1, after.size.1),
            ),
        )
    }

    fn held(self, size: (f32, f32), area: (f32, f32), origin: (f32, f32)) -> Self {
        let along = |origin: f32, slack: f32, focus: f32| {
            if slack.abs() < STILL {
                focus
            } else {
                origin / slack
            }
        };
        Self {
            zoom: self.zoom,
            focus: (
                along(origin.0, area.0 - size.0, self.focus.0),
                along(origin.1, area.1 - size.1, self.focus.1),
            ),
        }
        .settled()
    }
}
