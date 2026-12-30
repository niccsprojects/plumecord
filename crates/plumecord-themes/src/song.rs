use std::collections::BTreeMap;
use std::f32::consts::TAU;

use crate::Color;
use crate::derive::{Tones, index, oklab, resolve, rgb_of, starting_tint, token};
use crate::theme::{Base, Theme, Wallpaper};
use crate::wallpaper::{ImageError, small_square};

pub const SONG: &str = "song";
pub const SIZE: (u32, u32) = (1024, 640);

const LOOKS: u32 = 48;
const GRID: (usize, usize) = (64, 40);
const CELL: f32 = 0.025;
const MOST: usize = 4;
const LEAST_SHARE: f32 = 0.01;
const APART: [f32; 2] = [0.05, 0.085];
const GRAY: f32 = 0.03;
const ALIKE: f32 = 0.085;
const TAKEN: f32 = 0.155;
const CLOSE: f32 = 0.046;
const PALE: f32 = 0.05;
const COLORFUL: f32 = 0.03;
const TINTED: f32 = 0.012;
const ENOUGH: f32 = 0.22;
const YELLOW: f32 = 1.62;
const GOLD: f32 = 1.20;
const MARGIN: f32 = 1.02;
const ORDERS: [[usize; 3]; 6] = [
    [1, 2, 3],
    [1, 3, 2],
    [2, 1, 3],
    [2, 3, 1],
    [3, 1, 2],
    [3, 2, 1],
];
const RELATIVES: [[f32; 3]; 3] = [[-0.07, -1.1, 0.90], [0.07, 0.8, 0.85], [0.0, -1.7, 0.80]];
const EASY: f32 = 5.5;
const READABLE: f32 = 4.5;
const FITS: u8 = 32;
const SPOTS: [Spot; 6] = [
    Spot {
        of: 0,
        at: [0.16, 0.14],
        reach: 0.62,
        much: 1.15,
    },
    Spot {
        of: 1,
        at: [0.90, 0.22],
        reach: 0.56,
        much: 1.05,
    },
    Spot {
        of: 2,
        at: [0.72, 0.94],
        reach: 0.58,
        much: 1.00,
    },
    Spot {
        of: 3,
        at: [0.10, 0.88],
        reach: 0.50,
        much: 0.90,
    },
    Spot {
        of: 0,
        at: [0.50, 0.56],
        reach: 0.40,
        much: 0.55,
    },
    Spot {
        of: 1,
        at: [1.06, 0.78],
        reach: 0.38,
        much: 0.55,
    },
];

type Lab = [f32; 3];

struct Spot {
    of: usize,
    at: [f32; 2],
    reach: f32,
    much: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Pick {
    lab: Lab,
    share: f32,
}

#[derive(Clone, Copy)]
struct Tone {
    lab: Lab,
    weight: f32,
}

#[derive(Clone, Copy)]
struct Mood {
    light: [f32; 2],
    chroma: f32,
    floor: f32,
}

const DARK: Mood = Mood {
    light: [0.33, 0.64],
    chroma: 0.17,
    floor: 0.20,
};
const LIGHT: Mood = Mood {
    light: [0.76, 0.92],
    chroma: 0.11,
    floor: 0.97,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Limits {
    bright: bool,
    panel: Color,
    dim: f32,
    surfaces: f32,
    texts: Vec<(Color, f32)>,
}

const fn gray(value: u8) -> Color {
    Color::rgb(value, value, value)
}

fn is_bright(theme: &Theme) -> bool {
    let table = resolve(theme);
    let of = |name| token(&table, name).relative_luminance();
    of("chat-background-default") > of("text-default")
}

pub fn discord(read: impl Fn(&str) -> Option<Color>) -> Base {
    const TOLD: [&str; 4] = [
        "chat-background-default",
        "background-base-low",
        "background-base-lowest",
        "text-default",
    ];
    let shown = TOLD.map(&read);
    let far = |base: Base| {
        let table = resolve(&Theme {
            base: Some(base),
            ..Theme::default()
        });
        TOLD.iter()
            .zip(shown)
            .filter_map(|(name, shown)| {
                let (a, b) = (shown?, token(&table, name));
                Some([(a.r, b.r), (a.g, b.g), (a.b, b.b)])
            })
            .flatten()
            .map(|(a, b)| u32::from(a.abs_diff(b)))
            .sum::<u32>()
    };
    [Base::Dark, Base::Darker, Base::Midnight, Base::Light]
        .into_iter()
        .min_by_key(|base| far(*base))
        .unwrap_or(Base::Dark)
}

#[must_use]
pub fn dressed(theme: Option<&Theme>, discord: Base) -> Theme {
    let mut out = theme.cloned().unwrap_or_else(|| Theme {
        name: "Song".to_owned(),
        base: Some(discord),
        ..Theme::default()
    });
    let own = out
        .wallpaper
        .as_ref()
        .is_some_and(|wallpaper| wallpaper.image.is_some());
    if own {
        return out;
    }
    let tones = if is_bright(&out) {
        Tones {
            dark: gray(172),
            bright: gray(250),
        }
    } else {
        Tones {
            dark: gray(18),
            bright: gray(134),
        }
    };
    out.wallpaper = Some(Wallpaper {
        image: Some(SONG.to_owned()),
        tones: Some(tones),
        ..Wallpaper::default()
    });
    let surfaces = starting_tint(&out, tones);
    if let Some(wallpaper) = &mut out.wallpaper {
        wallpaper.surfaces = surfaces;
    }
    out
}

impl Limits {
    #[must_use]
    pub fn of(dressed: &Theme) -> Self {
        let theme = crate::derive::over_picture(dressed);
        let table = resolve(&theme);
        let (dim, surfaces) = theme
            .wallpaper
            .as_ref()
            .map_or((0.0, 1.0), |wallpaper| (wallpaper.dim, wallpaper.surfaces));
        let panel = token(&table, "chat-background-default").with_alpha(255);
        let texts = [
            ("text-default", EASY),
            ("text-muted", READABLE),
            ("text-link", READABLE),
            ("channels-default", READABLE),
        ]
        .into_iter()
        .filter(|(name, _)| index(name).is_some())
        .map(|(name, least)| {
            let color = token(&table, name).with_alpha(255);
            (
                color,
                least.min(color.contrast_ratio(panel) * 0.97 / MARGIN),
            )
        })
        .collect();
        Self {
            bright: is_bright(&theme),
            panel,
            dim,
            surfaces,
            texts,
        }
    }

    #[must_use]
    pub fn worst(&self, tone: Color) -> f32 {
        let back = tone
            .mix(Color::rgb(0, 0, 0), self.dim)
            .mix(self.panel, self.surfaces);
        self.texts
            .iter()
            .map(|(text, least)| text.contrast_ratio(back) / least)
            .fold(f32::MAX, f32::min)
    }

    const fn mood(&self) -> Mood {
        if self.bright { LIGHT } else { DARK }
    }
}

fn chroma([_, a, b]: Lab) -> f32 {
    a.hypot(b)
}

fn smooth(at: f32) -> f32 {
    let at = at.clamp(0.0, 1.0);
    at * at * 2.0f32.mul_add(-at, 3.0)
}

fn lerp(from: f32, to: f32, at: f32) -> f32 {
    (to - from).mul_add(at, from)
}

fn hue([_, a, b]: Lab) -> f32 {
    b.atan2(a)
}

fn hues_apart(a: f32, b: f32) -> f32 {
    let far = (a - b).abs() % TAU;
    far.min(TAU - far)
}

fn apart(a: Lab, b: Lab) -> f32 {
    ((a[0] - b[0]) * 0.45).hypot(a[1] - b[1]).hypot(a[2] - b[2])
}

fn bump(far: f32, reach: f32) -> f32 {
    let part = far / reach;
    part.mul_add(-part, 1.0).max(0.0).powi(2)
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a small cover and values around one"
)]
fn cells(pixels: &[Lab]) -> Vec<Pick> {
    let mut cells: BTreeMap<[i32; 3], (Lab, f32)> = BTreeMap::new();
    for &[l, a, b] in pixels {
        let keeps = smooth((l - 0.05) / 0.13);
        let lab = [l, a * keeps, b * keeps];
        let at = [l * 0.5, lab[1], lab[2]].map(|part| (part / CELL).floor() as i32);
        let (sum, count) = cells.entry(at).or_default();
        *sum = [0, 1, 2].map(|part| sum[part] + lab[part]);
        *count += 1.0;
    }
    let all = pixels.len().max(1) as f32;
    cells
        .into_values()
        .map(|(sum, count)| Pick {
            lab: sum.map(|part| part / count),
            share: count / all,
        })
        .collect()
}

fn worth(share: f32, lab: Lab) -> f32 {
    share.sqrt() * (0.03 + chroma(lab))
}

fn picked(cells: &[Pick]) -> Vec<Pick> {
    let loud = cells
        .iter()
        .map(|cell| cell.share * chroma(cell.lab).powi(2))
        .sum::<f32>()
        .sqrt();
    let step = lerp(APART[0], APART[1], smooth(loud / 0.09));
    let mut left: Vec<f32> = cells.iter().map(|cell| cell.share).collect();
    let mut taken: Vec<Lab> = Vec::with_capacity(MOST);
    let nearest = |lab: Lab, taken: &[Lab]| {
        taken
            .iter()
            .map(|known| apart(*known, lab))
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .unwrap_or((0, f32::MAX))
    };
    while taken.len() < MOST {
        let score = |lab: Lab| {
            let (_, far) = nearest(lab, &taken);
            if far < step {
                return 0.0;
            }
            let share: f32 = cells
                .iter()
                .zip(&left)
                .map(|(cell, left)| left * bump(apart(cell.lab, lab), ALIKE))
                .sum();
            if share < LEAST_SHARE {
                return 0.0;
            }
            worth(share, lab) * (far / 0.2).min(1.0)
        };
        let best = cells
            .iter()
            .map(|cell| (score(cell.lab), cell.lab))
            .filter(|(score, _)| *score > 0.0)
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((_, lab)) = best else { break };
        for (cell, left) in cells.iter().zip(&mut left) {
            *left *= 1.0 - bump(apart(cell.lab, lab), TAKEN);
        }
        taken.push(lab);
    }
    let mut shares = [0.0_f32; MOST];
    for cell in cells {
        shares[nearest(cell.lab, &taken).0] += cell.share;
    }
    let mut out: Vec<Pick> = taken
        .iter()
        .zip(shares)
        .map(|(lab, share)| {
            let mut sum = [0.0_f32; 3];
            let mut weight = 0.0;
            for cell in cells {
                let near = cell.share * bump(apart(cell.lab, *lab), CLOSE);
                sum = [0, 1, 2].map(|part| cell.lab[part].mul_add(near, sum[part]));
                weight += near;
            }
            Pick {
                lab: sum.map(|part| part / weight.max(1.0e-6)),
                share,
            }
        })
        .collect();
    let colorful = |pick: &Pick| chroma(pick.lab) >= COLORFUL;
    let share: f32 = out
        .iter()
        .filter(|pick| colorful(pick))
        .map(|pick| pick.share)
        .sum();
    if share >= ENOUGH {
        out.retain(|pick| colorful(pick) || (chroma(pick.lab) >= TINTED && pick.share >= 0.5));
    }
    out
}

fn turned([l, a, b]: Lab, by: f32) -> Lab {
    let (sin, cos) = by.sin_cos();
    [l, a.mul_add(cos, -b * sin), a.mul_add(sin, b * cos)]
}

fn richer(lab: Lab, light: f32, mood: &Mood) -> Lab {
    let old = chroma(lab);
    let dark = mood.floor < 0.5;
    let light = if dark {
        0.09f32.mul_add(-smooth(1.0 - old / PALE), light)
    } else {
        light
    };
    if old < 1.0e-4 {
        return [light, 0.0, 0.0];
    }
    let gray = smooth(old / GRAY);
    let new = (old * lerp(1.0, 1.3, gray))
        .mul_add(1.0, 0.014 * gray)
        .min(mood.chroma);
    let hue = hue(lab);
    if !dark {
        return [light, new * hue.cos(), new * hue.sin()];
    }
    let loud = smooth((old - 0.05) / 0.06);
    let yellow = smooth(1.0 - (hue - YELLOW).abs() / 0.55);
    let turn = (GOLD - hue).min(0.0) * 0.88 * loud * smooth((2.12 - hue) / 0.25);
    let new = lerp(new, new.min(0.13), yellow);
    let hue = hue + turn;
    [
        (0.05 * yellow).mul_add(loud, light),
        new * hue.cos(),
        new * hue.sin(),
    ]
}

fn palette(picks: &[Pick], mood: &Mood) -> [Tone; MOST] {
    let [low, high] = mood.light;
    let lights = || picks.iter().map(|pick| pick.lab[0]);
    let (least, most) = (
        lights().fold(f32::MAX, f32::min),
        lights().fold(f32::MIN, f32::max),
    );
    let spread = (most - least).max(1.0e-3);
    let count = f32::from(u8::try_from(picks.len().max(1)).unwrap_or(1));
    let covered: f32 = picks.iter().map(|pick| pick.share).sum();
    let weighed: f32 = picks.iter().map(|pick| pick.lab[0] * pick.share).sum();
    let real = f32::midpoint(lights().sum::<f32>() / count, weighed / covered.max(1.0e-3));
    let middle = lerp(low, high, lerp(0.35, 0.75, real));
    let reach = (high - low) * 0.5 * (spread / 0.35).min(1.0);
    let found: Vec<Tone> = picks
        .iter()
        .map(|pick| {
            let place = 2.0f32.mul_add((pick.lab[0] - least) / spread, -1.0);
            let light = place.mul_add(reach, middle).clamp(low, high);
            Tone {
                lab: richer(pick.lab, light, mood),
                weight: worth(pick.share, pick.lab),
            }
        })
        .collect();
    let step = (high - low) * 0.42;
    let tones: [Tone; MOST] = std::array::from_fn(|at| {
        if let Some(tone) = found.get(at) {
            return *tone;
        }
        let more = at - found.len();
        let from = found
            .get(more % found.len().max(1))
            .copied()
            .unwrap_or(Tone {
                lab: [middle, 0.0, 0.0],
                weight: 1.0,
            });
        let [turn, up, keeps] = RELATIVES[more % RELATIVES.len()];
        let [old, a, b] = turned(from.lab, turn);
        let within = |light: f32| light.clamp(low - 0.06, high);
        let mut light = within(step.mul_add(up, old));
        if (light - old).abs() < step * 0.4 {
            light = within(step.mul_add(-up, old));
        }
        Tone {
            lab: [light, a * keeps, b * keeps],
            weight: from.weight * 0.7,
        }
    });
    arranged(tones)
}

fn arranged(tones: [Tone; MOST]) -> [Tone; MOST] {
    let clash = |a: Tone, b: Tone| {
        hues_apart(hue(a.lab), hue(b.lab)).powi(2) * chroma(a.lab).min(chroma(b.lab))
    };
    let cost = |tones: &[Tone; MOST]| {
        let around: f32 = (0..MOST)
            .map(|at| clash(tones[at], tones[(at + 1) % MOST]))
            .sum();
        2.0e-3f32.mul_add(
            -tones[1].weight,
            1.0e-3f32.mul_add(-tones[2].weight, around),
        )
    };
    ORDERS
        .map(|[a, b, c]| [tones[0], tones[a], tones[b], tones[c]])
        .into_iter()
        .min_by(|a, b| cost(a).total_cmp(&cost(b)))
        .unwrap_or(tones)
}

fn seed(picks: &[Pick]) -> u32 {
    picks.iter().fold(0x811C_9DC5, |hash, pick| {
        pick.lab.iter().fold(hash, |hash, part| {
            (hash ^ (part * 64.0).round().to_bits()).wrapping_mul(0x0100_0193)
        })
    })
}

#[expect(clippy::cast_precision_loss, reason = "a small grid")]
fn field(tones: &[Tone; MOST], mood: &Mood, seed: u32) -> Vec<Lab> {
    let (wide, high) = GRID;
    let base = {
        let [l, a, b] = tones[0].lab;
        [lerp(l, mood.floor, 0.62), a * 0.72, b * 0.72]
    };
    let most = tones.iter().map(|tone| tone.weight).fold(1.0e-6, f32::max);
    let spots = SPOTS.map(|spot| {
        let weight = tones[spot.of].weight / most;
        (
            spot.at,
            spot.reach * lerp(0.80, 1.03, weight),
            spot.much * lerp(0.50, 1.12, weight),
            tones[spot.of].lab,
        )
    });
    let hues = tones.map(|tone| (chroma(tone.lab) >= GRAY).then(|| hue(tone.lab)));
    let flips = [seed & 0x100 != 0, seed & 0x1000 != 0];
    let phase = (seed >> 16 & 0xFF) as f32 / 255.0 * TAU;
    (0..wide * high)
        .map(|at| {
            let x = (at % wide) as f32 / (wide - 1) as f32;
            let y = (at / wide) as f32 / (high - 1) as f32;
            let u = if flips[0] { 1.0 - x } else { x };
            let v = if flips[1] { 1.0 - y } else { y };
            let u = 0.055f32.mul_add(4.4f32.mul_add(v, phase).sin(), u);
            let v = 0.065f32.mul_add(3.7f32.mul_add(u, 1.3 + phase).sin(), v);
            let mut sum = base.map(|part| part * 0.16);
            let mut weight = 0.16;
            let mut colorful = chroma(base) * 0.16;
            for (at, reach, much, color) in spots {
                let far = ((u - at[0]) * 1.25).hypot(v - at[1]) / reach;
                let share = much / far.mul_add(far, 1.0).powf(2.8);
                sum = [0, 1, 2].map(|part| color[part].mul_add(share, sum[part]));
                colorful = chroma(color).mul_add(share, colorful);
                weight += share;
            }
            let mut lab = sum.map(|part| part / weight);
            let (now, wanted) = (chroma(lab), colorful / weight);
            if now > 1.0e-4 {
                let made = hue(lab);
                let known = hues
                    .iter()
                    .flatten()
                    .map(|real| smooth(1.0 - (hues_apart(made, *real) - 0.1) / 0.9))
                    .fold(0.0, f32::max);
                let keep = 0.75 * known * smooth(now / (0.35 * wanted).max(1.0e-4));
                let by = lerp(1.0, wanted / now, keep);
                lab = [lab[0], lab[1] * by, lab[2] * by];
            }
            let shade = 0.5f32.mul_add(x, y) / 1.5;
            lab[0] += if mood.floor > 0.5 {
                0.02 * (0.5 - shade)
            } else {
                0.07 * (0.42 - shade)
            };
            lab
        })
        .collect()
}

fn inside(mut lab: Lab) -> [f32; 3] {
    let edge = |rgb: &[f32; 3]| rgb.iter().all(|part| (-0.0005..=1.0005).contains(part));
    lab[0] = lab[0].clamp(0.0, 1.0);
    let at = |keep: f32| rgb_of([lab[0], lab[1] * keep, lab[2] * keep]);
    let (mut low, mut high) = (0.0, 1.0);
    if edge(&at(1.0)) {
        low = 1.0;
    } else {
        for _ in 0..12 {
            let middle = f32::midpoint(low, high);
            if edge(&at(middle)) {
                low = middle;
            } else {
                high = middle;
            }
        }
    }
    at(low).map(|part| part.clamp(0.0, 1.0))
}

fn encoded(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055f32.mul_add(linear.powf(1.0 / 2.4), -0.055)
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "held between 0 and 255"
)]
fn byte(part: f32) -> u8 {
    (part * 255.0).round().clamp(0.0, 255.0) as u8
}

fn fitted(field: &[Lab], limits: &Limits) -> Vec<[f32; 3]> {
    let rest = if limits.bright { 0.985 } else { 0.12 };
    let at = |keep: f32| {
        field
            .iter()
            .map(|lab| {
                let much = lerp(0.35, 1.0, keep);
                inside([lerp(rest, lab[0], keep), lab[1] * much, lab[2] * much]).map(encoded)
            })
            .collect::<Vec<_>>()
    };
    let holds = |made: &[[f32; 3]]| {
        made.iter().all(|rgb| {
            let [r, g, b] = rgb.map(byte);
            limits.worst(Color::rgb(r, g, b)) >= MARGIN
        })
    };
    (0..=FITS)
        .map(|step| at(1.0 - f32::from(step) / f32::from(FITS)))
        .find(|made| holds(made))
        .unwrap_or_else(|| at(0.0))
}

fn weights(at: f32) -> [f32; 4] {
    let (one, two) = (at * at, at * at * at);
    [
        two.mul_add(-1.0, 3.0f32.mul_add(one, 3.0f32.mul_add(-at, 1.0))) / 6.0,
        3.0f32.mul_add(two, 6.0f32.mul_add(-one, 4.0)) / 6.0,
        (-3.0f32).mul_add(two, 3.0f32.mul_add(one, 3.0f32.mul_add(at, 1.0))) / 6.0,
        two / 6.0,
    ]
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a picture of a thousand pixels a side"
)]
fn taps(long: usize, grid: usize) -> Vec<([usize; 4], [f32; 4])> {
    (0..long)
        .map(|at| {
            let place = at as f32 / (long - 1).max(1) as f32 * (grid - 1) as f32;
            let first = place.floor();
            let near = first as usize;
            let cells = [near.saturating_sub(1), near, near + 1, near + 2];
            (cells.map(|cell| cell.min(grid - 1)), weights(place - first))
        })
        .collect()
}

fn drawn(field: &[[f32; 3]], (wide, high): (u32, u32)) -> Vec<u8> {
    let (wide, high) = (wide as usize, high as usize);
    let (across, down) = (taps(wide, GRID.0), taps(high, GRID.1));
    let mut noise = 0x9E37_79B9_u32;
    let mut out = Vec::with_capacity(wide * high * 4);
    for (rows, shares) in &down {
        let row: Vec<[f32; 3]> = (0..GRID.0)
            .map(|x| {
                [0, 1, 2].map(|part| {
                    rows.iter()
                        .zip(shares)
                        .map(|(y, share)| field[y * GRID.0 + x][part] * share)
                        .sum()
                })
            })
            .collect();
        for (cells, shares) in &across {
            noise ^= noise << 13;
            noise ^= noise >> 17;
            noise ^= noise << 5;
            let [one, two, ..] = noise.to_le_bytes();
            let grain = (f32::from(one) + f32::from(two) - 255.0) / 255.0 / 255.0;
            let [r, g, b] = [0, 1, 2].map(|part| {
                let color: f32 = cells
                    .iter()
                    .zip(shares)
                    .map(|(x, share)| row[*x][part] * share)
                    .sum();
                byte(color + grain)
            });
            out.extend_from_slice(&[b, g, r, u8::MAX]);
        }
    }
    out
}

pub fn backdrop(bytes: &[u8], limits: &Limits) -> Result<Vec<u8>, ImageError> {
    let pixels: Vec<Lab> = small_square(bytes, LOOKS)?
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| oklab(Color::rgb(r, g, b)))
        .collect();
    let picks = picked(&cells(&pixels));
    let mood = limits.mood();
    let tones = palette(&picks, &mood);
    let field = field(&tones, &mood, seed(&picks));
    Ok(drawn(&fitted(&field, limits), SIZE))
}
