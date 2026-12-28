use png::{BitDepth, ColorType, Compression};

use crate::emoji::MAX_SIDE;
use crate::wallpaper::{decode_png, png_header};

const LOBES: f32 = 2.0;
const CRISP: f32 = 1.0;
const SHARED: f32 = 1.5;
const SHARED_SIDE: usize = 72;

pub struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 4]>,
}

struct Reduced {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

fn sinc(x: f32) -> f32 {
    let x = x * std::f32::consts::PI;
    if x.abs() < 1.0e-4 { 1.0 } else { x.sin() / x }
}

#[expect(clippy::cast_precision_loss, reason = "sides of a small picture")]
fn shares(from: usize, to: usize, width: f32) -> Vec<Vec<(usize, f32)>> {
    let step = from as f32 / to as f32;
    let scale = step.max(1.0) * width;
    (0..to)
        .map(|at| {
            let center = (at as f32 + 0.5).mul_add(step, -0.5);
            let mut parts = (0..from)
                .filter_map(|pixel| {
                    let away = (pixel as f32 - center) / scale;
                    (away.abs() < LOBES).then(|| (pixel, sinc(away) * sinc(away / LOBES)))
                })
                .collect::<Vec<_>>();
            let sum = parts.iter().map(|(_, part)| part).sum::<f32>();
            for (_, part) in &mut parts {
                *part /= sum;
            }
            parts
        })
        .collect()
}

#[expect(
    clippy::suboptimal_flops,
    reason = "a fused step is a slow call on processors we have to run on"
)]
fn add(sum: &mut [f32; 4], pixel: [f32; 4], part: f32) {
    for (sum, value) in sum.iter_mut().zip(pixel) {
        *sum += value * part;
    }
}

fn premultiplied([red, green, blue, alpha]: [u8; 4]) -> [f32; 4] {
    let alpha = f32::from(alpha);
    let share = alpha / 255.0;
    [
        f32::from(red) * share,
        f32::from(green) * share,
        f32::from(blue) * share,
        alpha,
    ]
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "rounded and at most 255"
)]
const fn byte(value: f32) -> u8 {
    value.round().clamp(0.0, 255.0) as u8
}

fn straight([red, green, blue, alpha]: [f32; 4]) -> [u8; 4] {
    let part = |color: f32| {
        if alpha > 0.0 {
            byte(color * 255.0 / alpha)
        } else {
            0
        }
    };
    [part(red), part(green), part(blue), byte(alpha)]
}

impl Picture {
    #[must_use]
    pub fn read(png: &[u8]) -> Option<Self> {
        let (width, height) = png_header(png)?;
        let small = |side| (1..=MAX_SIDE).contains(&side);
        if !small(width) || !small(height) {
            return None;
        }
        let (bytes, channels) = decode_png(png, width, height).ok()?;
        let pixels = bytes
            .chunks_exact(channels)
            .map(|pixel| match *pixel {
                [red, green, blue, alpha] => Some([red, green, blue, alpha]),
                [red, green, blue] => Some([red, green, blue, u8::MAX]),
                [gray, alpha] => Some([gray, gray, gray, alpha]),
                [gray] => Some([gray, gray, gray, u8::MAX]),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let (width, height) = (width as usize, height as usize);
        (pixels.len() == width * height).then_some(Self {
            width,
            height,
            pixels,
        })
    }

    fn within(&self, wide: usize, high: usize, width: f32) -> Reduced {
        let [to_width, to_height] = if self.width * high <= self.height * wide {
            [(self.width * high / self.height).max(1), high]
        } else {
            [wide, (self.height * wide / self.width).max(1)]
        };
        let columns = shares(self.width, to_width, width);
        let mut lines = vec![[0.0_f32; 4]; to_width * self.height];
        for (out, line) in lines
            .chunks_exact_mut(to_width)
            .zip(self.pixels.chunks_exact(self.width))
        {
            let line = line.iter().copied().map(premultiplied).collect::<Vec<_>>();
            for (sum, column) in out.iter_mut().zip(&columns) {
                for &(at, part) in column {
                    add(sum, line[at], part);
                }
            }
        }
        let mut pixels = vec![[0.0_f32; 4]; to_width * to_height];
        for (out, row) in
            pixels
                .chunks_exact_mut(to_width)
                .zip(shares(self.height, to_height, width))
        {
            for (at, part) in row {
                for (sum, &pixel) in out.iter_mut().zip(&lines[at * to_width..]) {
                    add(sum, pixel, part);
                }
            }
            for [red, green, blue, alpha] in out {
                *alpha = alpha.clamp(0.0, 255.0);
                for color in [red, green, blue] {
                    *color = color.clamp(0.0, *alpha);
                }
            }
        }
        Reduced {
            width: to_width,
            height: to_height,
            pixels,
        }
    }

    pub fn fill(&self, pixmap: &mut [u8], width: usize, height: usize) -> bool {
        if width == 0 || height == 0 || pixmap.len() != width * height * 4 {
            return false;
        }
        pixmap.fill(0);
        self.place(pixmap, width, [0, 0, width, height], |pixel| {
            pixel.map(byte)
        });
        true
    }

    pub(crate) fn place(
        &self,
        tile: &mut [u8],
        width: usize,
        [left, top, wide, high]: [usize; 4],
        color: impl Fn([f32; 4]) -> [u8; 4],
    ) {
        let reduced = self.within(wide, high, CRISP);
        let left = left + (wide - reduced.width) / 2;
        let top = top + (high - reduced.height) / 2;
        for (y, line) in reduced.pixels.chunks_exact(reduced.width).enumerate() {
            let at = ((top + y) * width + left) * 4;
            let row = tile[at..at + reduced.width * 4].as_chunks_mut::<4>().0;
            for (out, &pixel) in row.iter_mut().zip(line) {
                *out = color(pixel);
            }
        }
    }

    pub(crate) fn glyph(&self, tile: &mut [u8], width: usize, ink: [usize; 4]) {
        self.place(tile, width, ink, |pixel| {
            let [red, green, blue, alpha] = straight(pixel);
            [blue, green, red, alpha]
        });
    }

    pub(crate) fn shared(&self) -> Option<Vec<u8>> {
        let reduced = self.within(SHARED_SIDE, SHARED_SIDE, SHARED);
        let pixels = reduced
            .pixels
            .into_iter()
            .flat_map(straight)
            .collect::<Vec<_>>();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(
            &mut bytes,
            u32::try_from(reduced.width).ok()?,
            u32::try_from(reduced.height).ok()?,
        );
        encoder.set_color(ColorType::Rgba);
        encoder.set_depth(BitDepth::Eight);
        encoder.set_compression(Compression::Fastest);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&pixels).ok()?;
        writer.finish().ok()?;
        Some(bytes)
    }
}
