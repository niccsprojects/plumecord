use phoenix_themes::{Color, parse_css_color};

const MAX_DEPTH: usize = 32;

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Number(f64),
    Percent(f64),
    Angle(f64),
    Ident(String),
    Function(String),
    Hash(String),
    Open,
    Close,
    Comma,
    Slash,
    Plus,
    Minus,
    Star,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Srgb,
    SrgbLinear,
    Hsl,
    Lab,
    Lch,
    Oklab,
    Oklch,
}

#[derive(Clone, Copy, Debug)]
struct Rgba {
    rgb: [f64; 3],
    alpha: f64,
}

#[derive(Clone, Copy)]
struct Channel<'a> {
    scale: Option<f64>,
    keywords: &'a [(&'a str, f64)],
}

#[must_use]
pub fn evaluate(text: &str) -> Option<Color> {
    let lower = text.trim().to_ascii_lowercase();
    read(&lower).or_else(|| parse_css_color(&lower))
}

fn read(text: &str) -> Option<Color> {
    let mut parser = Parser {
        tokens: tokenize(text)?,
        pos: 0,
        depth: 0,
    };
    let color = parser.color()?;
    (parser.pos == parser.tokens.len()).then(|| to_color(color))?
}

fn to_color(color: Rgba) -> Option<Color> {
    let byte = |value: f64| -> Option<u8> {
        if value.is_nan() {
            return None;
        }
        #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let scaled = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        Some(scaled)
    };
    Some(Color::rgba(
        byte(color.rgb[0])?,
        byte(color.rgb[1])?,
        byte(color.rgb[2])?,
        byte(color.alpha)?,
    ))
}

fn tokenize(text: &str) -> Option<Vec<Token>> {
    let bytes = text.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        let next = bytes.get(i + 1).copied();
        let starts_number = |at: usize| {
            bytes.get(at).is_some_and(u8::is_ascii_digit)
                || (bytes.get(at) == Some(&b'.')
                    && bytes.get(at + 1).is_some_and(u8::is_ascii_digit))
        };
        match byte {
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => i += 1,
            b'(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            b')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            b',' => {
                tokens.push(Token::Comma);
                i += 1;
            }
            b'/' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            b'*' => {
                tokens.push(Token::Star);
                i += 1;
            }
            b'#' => {
                let end = ident_end(bytes, i + 1);
                tokens.push(Token::Hash(text[i + 1..end].to_owned()));
                i = end;
            }
            b'+' | b'-' if starts_number(i + 1) => {
                let (token, end) = number(text, i)?;
                tokens.push(token);
                i = end;
            }
            b'-' if next.is_some_and(|c| c.is_ascii_alphabetic() || c == b'-' || c == b'_') => {
                i = ident(text, i, &mut tokens);
            }
            b'+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            b'-' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            _ if starts_number(i) => {
                let (token, end) = number(text, i)?;
                tokens.push(token);
                i = end;
            }
            _ if byte.is_ascii_alphabetic() || byte == b'_' => {
                i = ident(text, i, &mut tokens);
            }
            _ => return None,
        }
    }
    Some(tokens)
}

fn ident_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&c| !(c.is_ascii_alphanumeric() || c == b'-' || c == b'_'))
        .map_or(bytes.len(), |offset| from + offset)
}

fn ident(text: &str, start: usize, tokens: &mut Vec<Token>) -> usize {
    let end = ident_end(text.as_bytes(), start);
    let name = text[start..end].to_owned();
    if text.as_bytes().get(end) == Some(&b'(') {
        tokens.push(Token::Function(name));
        end + 1
    } else {
        tokens.push(Token::Ident(name));
        end
    }
}

fn number(text: &str, start: usize) -> Option<(Token, usize)> {
    let bytes = text.as_bytes();
    let digits = |from: usize| {
        bytes[from..]
            .iter()
            .position(|c| !c.is_ascii_digit())
            .map_or(bytes.len(), |offset| from + offset)
    };
    let mut end = start + usize::from(matches!(bytes[start], b'+' | b'-'));
    end = digits(end);
    if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
        end = digits(end + 1);
    }
    if matches!(bytes.get(end), Some(b'e')) {
        let sign = usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
        if bytes.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) {
            end = digits(end + 1 + sign);
        }
    }
    let value: f64 = text[start..end].parse().ok()?;
    if !value.is_finite() {
        return None;
    }
    if bytes.get(end) == Some(&b'%') {
        return Some((Token::Percent(value), end + 1));
    }
    let unit_end = ident_end(bytes, end);
    let degrees = match &text[end..unit_end] {
        "" => return Some((Token::Number(value), end)),
        "deg" => value,
        "turn" => value * 360.0,
        "grad" => value * 0.9,
        "rad" => value.to_degrees(),
        _ => return None,
    };
    Some((Token::Angle(degrees), unit_end))
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.pos).cloned();
        self.pos += 1;
        token
    }

    fn eat(&mut self, token: &Token) -> bool {
        let found = self.peek() == Some(token);
        if found {
            self.pos += 1;
        }
        found
    }

    fn expect(&mut self, token: &Token) -> Option<()> {
        self.eat(token).then_some(())
    }

    fn nested<T>(&mut self, inner: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        if self.depth >= MAX_DEPTH {
            return None;
        }
        self.depth += 1;
        let result = inner(self);
        self.depth -= 1;
        result
    }

    fn color(&mut self) -> Option<Rgba> {
        match self.next()? {
            Token::Hash(digits) => parse_css_color(&format!("#{digits}")).map(Rgba::from),
            Token::Ident(name) => named(&name)
                .or_else(|| parse_css_color(&name))
                .map(Rgba::from),
            Token::Function(name) => {
                let space = match name.as_str() {
                    "rgb" | "rgba" => Space::Srgb,
                    "hsl" | "hsla" => Space::Hsl,
                    "lab" => Space::Lab,
                    "lch" => Space::Lch,
                    "oklab" => Space::Oklab,
                    "oklch" => Space::Oklch,
                    "color-mix" => return self.nested(Self::mix),
                    _ => return None,
                };
                self.nested(|parser| parser.function(space))
            }
            _ => None,
        }
    }

    fn function(&mut self, space: Space) -> Option<Rgba> {
        let origin = if self.eat(&Token::Ident("from".to_owned())) {
            let origin = self.color()?;
            let [a, b, c] = space
                .components(origin.rgb)
                .map(|v| if v.is_nan() { 0.0 } else { v });
            Some((space.keywords(), [a, b, c, origin.alpha]))
        } else {
            None
        };
        let keywords: Vec<(&str, f64)> =
            origin.map_or_default(|(names, values)| names.into_iter().zip(values).collect());
        let scales = space.scales();
        let channel = |index: usize| Channel {
            scale: scales[index],
            keywords: &keywords,
        };
        let alpha_channel = Channel {
            scale: Some(1.0),
            keywords: &keywords,
        };
        let first = self.component(channel(0))?;
        let legacy = origin.is_none() && self.eat(&Token::Comma);
        let second = self.component(channel(1))?;
        if legacy {
            self.expect(&Token::Comma)?;
        }
        let third = self.component(channel(2))?;
        let alpha = if (legacy && self.eat(&Token::Comma)) || (!legacy && self.eat(&Token::Slash)) {
            self.component(alpha_channel)?
        } else {
            origin.map_or(1.0, |(_, values)| values[3])
        };
        self.expect(&Token::Close)?;
        Some(Rgba {
            rgb: space.to_srgb([first, second, third]),
            alpha: alpha.clamp(0.0, 1.0),
        })
    }

    fn mix(&mut self) -> Option<Rgba> {
        self.expect(&Token::Ident("in".to_owned()))?;
        let space = match self.next()? {
            Token::Ident(name) => match name.as_str() {
                "srgb" => Space::Srgb,
                "srgb-linear" => Space::SrgbLinear,
                "hsl" => Space::Hsl,
                "lab" => Space::Lab,
                "lch" => Space::Lch,
                "oklab" => Space::Oklab,
                "oklch" => Space::Oklch,
                _ => return None,
            },
            _ => return None,
        };
        self.expect(&Token::Comma)?;
        let (first, p1) = self.mix_item()?;
        self.expect(&Token::Comma)?;
        let (second, p2) = self.mix_item()?;
        self.expect(&Token::Close)?;
        mix(space, first, p1, second, p2)
    }

    fn mix_item(&mut self) -> Option<(Rgba, Option<f64>)> {
        let mut percent = self.percent();
        let color = self.color()?;
        if percent.is_none() {
            percent = self.percent();
        }
        Some((color, percent))
    }

    fn percent(&mut self) -> Option<f64> {
        if let Some(&Token::Percent(value)) = self.peek() {
            self.pos += 1;
            Some(value)
        } else {
            None
        }
    }

    fn component(&mut self, channel: Channel) -> Option<f64> {
        let value = if self.eat(&Token::Ident("none".to_owned())) {
            0.0
        } else {
            self.leaf(channel)?
        };
        value.is_finite().then_some(value)
    }

    fn leaf(&mut self, channel: Channel) -> Option<f64> {
        match self.next()? {
            Token::Number(value) => Some(value),
            Token::Percent(value) => channel.scale.map(|scale| value * scale / 100.0),
            Token::Angle(degrees) => channel.scale.is_none().then_some(degrees),
            Token::Ident(name) => match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                _ => channel
                    .keywords
                    .iter()
                    .find(|(keyword, _)| *keyword == name)
                    .map(|&(_, value)| value),
            },
            Token::Function(name) if name == "calc" => self.nested(|parser| {
                let value = parser.sum(channel)?;
                parser.expect(&Token::Close)?;
                Some(value)
            }),
            _ => None,
        }
    }

    fn sum(&mut self, channel: Channel) -> Option<f64> {
        let mut value = self.product(channel)?;
        loop {
            if self.eat(&Token::Plus) {
                value += self.product(channel)?;
            } else if self.eat(&Token::Minus) {
                value -= self.product(channel)?;
            } else {
                return value.is_finite().then_some(value);
            }
        }
    }

    fn product(&mut self, channel: Channel) -> Option<f64> {
        let mut value = self.factor(channel)?;
        loop {
            if self.eat(&Token::Star) {
                value *= self.factor(channel)?;
            } else if self.eat(&Token::Slash) {
                let divisor = self.factor(channel)?;
                if divisor == 0.0 {
                    return None;
                }
                value /= divisor;
            } else {
                return value.is_finite().then_some(value);
            }
        }
    }

    fn factor(&mut self, channel: Channel) -> Option<f64> {
        if self.eat(&Token::Open) {
            self.nested(|parser| {
                let value = parser.sum(channel)?;
                parser.expect(&Token::Close)?;
                Some(value)
            })
        } else {
            self.leaf(channel)
        }
    }
}

fn mix(space: Space, first: Rgba, p1: Option<f64>, second: Rgba, p2: Option<f64>) -> Option<Rgba> {
    let (p1, p2) = match (p1, p2) {
        (None, None) => (50.0, 50.0),
        (Some(p1), None) => (p1, 100.0 - p1),
        (None, Some(p2)) => (100.0 - p2, p2),
        (Some(p1), Some(p2)) => (p1, p2),
    };
    if !(0.0..=100.0).contains(&p1) || !(0.0..=100.0).contains(&p2) {
        return None;
    }
    let total = p1 + p2;
    if total <= 0.0 {
        return None;
    }
    let (w1, w2) = (p1 / total, p2 / total);
    let leftover = (total / 100.0).min(1.0);
    let mut a = space.components(first.rgb);
    let mut b = space.components(second.rgb);
    let hue = space.hue_index();
    if let Some(h) = hue {
        match (a[h].is_nan(), b[h].is_nan()) {
            (true, true) => (a[h], b[h]) = (0.0, 0.0),
            (true, false) => a[h] = b[h],
            (false, true) => b[h] = a[h],
            (false, false) => {
                let delta = b[h] - a[h];
                if delta > 180.0 {
                    a[h] += 360.0;
                } else if delta < -180.0 {
                    b[h] += 360.0;
                }
            }
        }
    }
    let alpha = first.alpha.mul_add(w1, second.alpha * w2);
    let mut mixed = [0.0; 3];
    for (index, out) in mixed.iter_mut().enumerate() {
        *out = if Some(index) == hue {
            a[index].mul_add(w1, b[index] * w2).rem_euclid(360.0)
        } else if alpha > 0.0 {
            (a[index] * first.alpha).mul_add(w1, b[index] * second.alpha * w2) / alpha
        } else {
            a[index].mul_add(w1, b[index] * w2)
        };
    }
    Some(Rgba {
        rgb: space.to_srgb(mixed),
        alpha: (alpha * leftover).clamp(0.0, 1.0),
    })
}

impl From<Color> for Rgba {
    fn from(color: Color) -> Self {
        Self {
            rgb: [color.r, color.g, color.b].map(|c| f64::from(c) / 255.0),
            alpha: f64::from(color.a) / 255.0,
        }
    }
}

impl Space {
    const fn keywords(self) -> [&'static str; 4] {
        match self {
            Self::Srgb | Self::SrgbLinear => ["r", "g", "b", "alpha"],
            Self::Hsl => ["h", "s", "l", "alpha"],
            Self::Lab | Self::Oklab => ["l", "a", "b", "alpha"],
            Self::Lch | Self::Oklch => ["l", "c", "h", "alpha"],
        }
    }

    const fn scales(self) -> [Option<f64>; 3] {
        match self {
            Self::Srgb => [Some(255.0); 3],
            Self::SrgbLinear => [Some(1.0); 3],
            Self::Hsl => [None, Some(100.0), Some(100.0)],
            Self::Lab => [Some(100.0), Some(125.0), Some(125.0)],
            Self::Lch => [Some(100.0), Some(150.0), None],
            Self::Oklab => [Some(1.0), Some(0.4), Some(0.4)],
            Self::Oklch => [Some(1.0), Some(0.4), None],
        }
    }

    const fn hue_index(self) -> Option<usize> {
        match self {
            Self::Hsl => Some(0),
            Self::Lch | Self::Oklch => Some(2),
            _ => None,
        }
    }

    fn to_srgb(self, values: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Srgb => values.map(|v| v / 255.0),
            Self::SrgbLinear => values.map(gamma),
            Self::Hsl => hsl_to_srgb(values),
            Self::Lab => lab_to_srgb(values),
            Self::Lch => lab_to_srgb(polar_to_lab(values)),
            Self::Oklab => oklab_to_srgb(values),
            Self::Oklch => oklab_to_srgb(polar_to_lab(values)),
        }
    }

    fn components(self, rgb: [f64; 3]) -> [f64; 3] {
        match self {
            Self::Srgb => rgb.map(|v| v * 255.0),
            Self::SrgbLinear => rgb.map(linear),
            Self::Hsl => srgb_to_hsl(rgb),
            Self::Lab => srgb_to_lab(rgb),
            Self::Lch => lab_to_polar(srgb_to_lab(rgb), 0.0015),
            Self::Oklab => srgb_to_oklab(rgb),
            Self::Oklch => lab_to_polar(srgb_to_oklab(rgb), 0.000_004),
        }
    }
}

fn named(name: &str) -> Option<Color> {
    let index = NAMED.binary_search_by_key(&name, |&(key, _)| key).ok()?;
    let [r, g, b] = NAMED[index].1;
    Some(Color::rgb(r, g, b))
}

fn linear(c: f64) -> f64 {
    let magnitude = c.abs();
    if magnitude <= 0.040_45 {
        c / 12.92
    } else {
        c.signum() * ((magnitude + 0.055) / 1.055).powf(2.4)
    }
}

fn gamma(c: f64) -> f64 {
    let magnitude = c.abs();
    if magnitude <= 0.003_130_8 {
        c * 12.92
    } else {
        c.signum() * 1.055f64.mul_add(magnitude.powf(1.0 / 2.4), -0.055)
    }
}

fn multiply(matrix: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0].mul_add(v[0], row[1].mul_add(v[1], row[2] * v[2])))
}

fn hsl_to_srgb([hue, saturation, lightness]: [f64; 3]) -> [f64; 3] {
    let hue = if hue.is_nan() {
        0.0
    } else {
        hue.rem_euclid(360.0)
    };
    let s = (saturation / 100.0).clamp(0.0, 1.0);
    let l = (lightness / 100.0).clamp(0.0, 1.0);
    let amount = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f64| {
        let k = (n + hue / 30.0).rem_euclid(12.0);
        amount.mul_add(-(k - 3.0).min(9.0 - k).clamp(-1.0, 1.0), l)
    })
}

fn srgb_to_hsl(rgb: [f64; 3]) -> [f64; 3] {
    let [red, green, blue] = rgb.map(|c| c.clamp(0.0, 1.0));
    let max = red.max(green).max(blue);
    let min = red.min(green).min(blue);
    let lightness = f64::midpoint(max, min);
    let delta = max - min;
    if delta <= 1e-9 {
        return [f64::NAN, 0.0, lightness * 100.0];
    }
    let saturation = if lightness <= 0.0 || lightness >= 1.0 {
        0.0
    } else {
        (max - lightness) / lightness.min(1.0 - lightness)
    };
    let sector = if (max - red).abs() <= f64::EPSILON {
        (green - blue) / delta + if green < blue { 6.0 } else { 0.0 }
    } else if (max - green).abs() <= f64::EPSILON {
        (blue - red) / delta + 2.0
    } else {
        (red - green) / delta + 4.0
    };
    [sector * 60.0, saturation * 100.0, lightness * 100.0]
}

const SRGB_TO_XYZ: [[f64; 3]; 3] = [
    [
        0.412_390_799_265_959_3,
        0.357_584_339_383_878,
        0.180_480_788_401_834_3,
    ],
    [
        0.212_639_005_871_510_27,
        0.715_168_678_767_756,
        0.072_192_315_360_733_71,
    ],
    [
        0.019_330_818_715_591_82,
        0.119_194_779_794_625_98,
        0.950_532_152_249_660_7,
    ],
];
const XYZ_TO_SRGB: [[f64; 3]; 3] = [
    [
        3.240_969_941_904_522_6,
        -1.537_383_177_570_094,
        -0.498_610_760_293_003_4,
    ],
    [
        -0.969_243_636_280_879_6,
        1.875_967_501_507_720_2,
        0.041_555_057_407_175_59,
    ],
    [
        0.055_630_079_696_993_66,
        -0.203_976_958_888_976_52,
        1.056_971_514_242_878_6,
    ],
];
const D65_TO_D50: [[f64; 3]; 3] = [
    [
        1.047_929_820_840_548_8,
        0.022_946_793_341_019_088,
        -0.050_192_229_543_135_57,
    ],
    [
        0.029_627_815_688_159_344,
        0.990_434_484_573_249,
        -0.017_073_825_029_385_14,
    ],
    [
        -0.009_243_058_152_591_178,
        0.015_055_144_896_577_895,
        0.751_874_289_958_000_8,
    ],
];
const D50_TO_D65: [[f64; 3]; 3] = [
    [
        0.955_473_452_704_218_2,
        -0.023_098_536_874_261_423,
        0.063_259_308_661_021_7,
    ],
    [
        -0.028_369_706_963_208_136,
        1.009_995_458_005_822_6,
        0.021_041_398_966_943_008,
    ],
    [
        0.012_314_001_688_319_899,
        -0.020_507_696_433_477_912,
        1.330_365_936_608_075_3,
    ],
];
const D50_WHITE: [f64; 3] = [0.964_295_676_429_567_7, 1.0, 0.825_104_602_510_460_2];
const LAB_EPSILON: f64 = 216.0 / 24389.0;
const LAB_KAPPA: f64 = 24389.0 / 27.0;

fn srgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let xyz = multiply(&D65_TO_D50, multiply(&SRGB_TO_XYZ, rgb.map(linear)));
    let [fx, fy, fz] = [0, 1, 2].map(|i| {
        let t = xyz[i] / D50_WHITE[i];
        if t > LAB_EPSILON {
            t.cbrt()
        } else {
            LAB_KAPPA.mul_add(t, 16.0) / 116.0
        }
    });
    [
        116.0f64.mul_add(fy, -16.0),
        500.0 * (fx - fy),
        200.0 * (fy - fz),
    ]
}

fn lab_to_srgb([lightness, a, b]: [f64; 3]) -> [f64; 3] {
    let lightness = lightness.clamp(0.0, 100.0);
    let fy = (lightness + 16.0) / 116.0;
    let fx = a / 500.0 + fy;
    let fz = fy - b / 200.0;
    let cube_or_linear = |f: f64| {
        let cube = f.powi(3);
        if cube > LAB_EPSILON {
            cube
        } else {
            116.0f64.mul_add(f, -16.0) / LAB_KAPPA
        }
    };
    let y = if lightness > LAB_KAPPA * LAB_EPSILON {
        fy.powi(3)
    } else {
        lightness / LAB_KAPPA
    };
    let xyz = [
        cube_or_linear(fx) * D50_WHITE[0],
        y,
        cube_or_linear(fz) * D50_WHITE[2],
    ];
    multiply(&XYZ_TO_SRGB, multiply(&D50_TO_D65, xyz)).map(gamma)
}

const SRGB_TO_LMS: [[f64; 3]; 3] = [
    [0.412_221_470_8, 0.536_332_536_3, 0.051_445_992_9],
    [0.211_903_498_2, 0.680_699_545_1, 0.107_396_956_6],
    [0.088_302_461_9, 0.281_718_837_6, 0.629_978_700_5],
];
const LMS_TO_OKLAB: [[f64; 3]; 3] = [
    [0.210_454_255_3, 0.793_617_785, -0.004_072_046_8],
    [1.977_998_495_1, -2.428_592_205, 0.450_593_709_9],
    [0.025_904_037_1, 0.782_771_766_2, -0.808_675_766],
];
const OKLAB_TO_LMS: [[f64; 3]; 3] = [
    [1.0, 0.396_337_777_4, 0.215_803_757_3],
    [1.0, -0.105_561_345_8, -0.063_854_172_8],
    [1.0, -0.089_484_177_5, -1.291_485_548],
];
const LMS_TO_SRGB: [[f64; 3]; 3] = [
    [4.076_741_662_1, -3.307_711_591_3, 0.230_969_929_2],
    [-1.268_438_004_6, 2.609_757_401_1, -0.341_319_396_5],
    [-0.004_196_086_3, -0.703_418_614_7, 1.707_614_701],
];

fn srgb_to_oklab(rgb: [f64; 3]) -> [f64; 3] {
    let lms = multiply(&SRGB_TO_LMS, rgb.map(linear)).map(f64::cbrt);
    multiply(&LMS_TO_OKLAB, lms)
}

fn oklab_to_srgb([lightness, a, b]: [f64; 3]) -> [f64; 3] {
    let lms = multiply(&OKLAB_TO_LMS, [lightness.clamp(0.0, 1.0), a, b]).map(|v| v.powi(3));
    multiply(&LMS_TO_SRGB, lms).map(gamma)
}

fn lab_to_polar([lightness, a, b]: [f64; 3], achromatic: f64) -> [f64; 3] {
    let chroma = a.hypot(b);
    let hue = if chroma <= achromatic {
        f64::NAN
    } else {
        b.atan2(a).to_degrees().rem_euclid(360.0)
    };
    [lightness, chroma, hue]
}

fn polar_to_lab([lightness, chroma, hue]: [f64; 3]) -> [f64; 3] {
    let chroma = chroma.max(0.0);
    let radians = if hue.is_nan() { 0.0 } else { hue.to_radians() };
    [lightness, chroma * radians.cos(), chroma * radians.sin()]
}

const NAMED: [(&str, [u8; 3]); 148] = [
    ("aliceblue", [0xf0, 0xf8, 0xff]),
    ("antiquewhite", [0xfa, 0xeb, 0xd7]),
    ("aqua", [0x00, 0xff, 0xff]),
    ("aquamarine", [0x7f, 0xff, 0xd4]),
    ("azure", [0xf0, 0xff, 0xff]),
    ("beige", [0xf5, 0xf5, 0xdc]),
    ("bisque", [0xff, 0xe4, 0xc4]),
    ("black", [0x00, 0x00, 0x00]),
    ("blanchedalmond", [0xff, 0xeb, 0xcd]),
    ("blue", [0x00, 0x00, 0xff]),
    ("blueviolet", [0x8a, 0x2b, 0xe2]),
    ("brown", [0xa5, 0x2a, 0x2a]),
    ("burlywood", [0xde, 0xb8, 0x87]),
    ("cadetblue", [0x5f, 0x9e, 0xa0]),
    ("chartreuse", [0x7f, 0xff, 0x00]),
    ("chocolate", [0xd2, 0x69, 0x1e]),
    ("coral", [0xff, 0x7f, 0x50]),
    ("cornflowerblue", [0x64, 0x95, 0xed]),
    ("cornsilk", [0xff, 0xf8, 0xdc]),
    ("crimson", [0xdc, 0x14, 0x3c]),
    ("cyan", [0x00, 0xff, 0xff]),
    ("darkblue", [0x00, 0x00, 0x8b]),
    ("darkcyan", [0x00, 0x8b, 0x8b]),
    ("darkgoldenrod", [0xb8, 0x86, 0x0b]),
    ("darkgray", [0xa9, 0xa9, 0xa9]),
    ("darkgreen", [0x00, 0x64, 0x00]),
    ("darkgrey", [0xa9, 0xa9, 0xa9]),
    ("darkkhaki", [0xbd, 0xb7, 0x6b]),
    ("darkmagenta", [0x8b, 0x00, 0x8b]),
    ("darkolivegreen", [0x55, 0x6b, 0x2f]),
    ("darkorange", [0xff, 0x8c, 0x00]),
    ("darkorchid", [0x99, 0x32, 0xcc]),
    ("darkred", [0x8b, 0x00, 0x00]),
    ("darksalmon", [0xe9, 0x96, 0x7a]),
    ("darkseagreen", [0x8f, 0xbc, 0x8f]),
    ("darkslateblue", [0x48, 0x3d, 0x8b]),
    ("darkslategray", [0x2f, 0x4f, 0x4f]),
    ("darkslategrey", [0x2f, 0x4f, 0x4f]),
    ("darkturquoise", [0x00, 0xce, 0xd1]),
    ("darkviolet", [0x94, 0x00, 0xd3]),
    ("deeppink", [0xff, 0x14, 0x93]),
    ("deepskyblue", [0x00, 0xbf, 0xff]),
    ("dimgray", [0x69, 0x69, 0x69]),
    ("dimgrey", [0x69, 0x69, 0x69]),
    ("dodgerblue", [0x1e, 0x90, 0xff]),
    ("firebrick", [0xb2, 0x22, 0x22]),
    ("floralwhite", [0xff, 0xfa, 0xf0]),
    ("forestgreen", [0x22, 0x8b, 0x22]),
    ("fuchsia", [0xff, 0x00, 0xff]),
    ("gainsboro", [0xdc, 0xdc, 0xdc]),
    ("ghostwhite", [0xf8, 0xf8, 0xff]),
    ("gold", [0xff, 0xd7, 0x00]),
    ("goldenrod", [0xda, 0xa5, 0x20]),
    ("gray", [0x80, 0x80, 0x80]),
    ("green", [0x00, 0x80, 0x00]),
    ("greenyellow", [0xad, 0xff, 0x2f]),
    ("grey", [0x80, 0x80, 0x80]),
    ("honeydew", [0xf0, 0xff, 0xf0]),
    ("hotpink", [0xff, 0x69, 0xb4]),
    ("indianred", [0xcd, 0x5c, 0x5c]),
    ("indigo", [0x4b, 0x00, 0x82]),
    ("ivory", [0xff, 0xff, 0xf0]),
    ("khaki", [0xf0, 0xe6, 0x8c]),
    ("lavender", [0xe6, 0xe6, 0xfa]),
    ("lavenderblush", [0xff, 0xf0, 0xf5]),
    ("lawngreen", [0x7c, 0xfc, 0x00]),
    ("lemonchiffon", [0xff, 0xfa, 0xcd]),
    ("lightblue", [0xad, 0xd8, 0xe6]),
    ("lightcoral", [0xf0, 0x80, 0x80]),
    ("lightcyan", [0xe0, 0xff, 0xff]),
    ("lightgoldenrodyellow", [0xfa, 0xfa, 0xd2]),
    ("lightgray", [0xd3, 0xd3, 0xd3]),
    ("lightgreen", [0x90, 0xee, 0x90]),
    ("lightgrey", [0xd3, 0xd3, 0xd3]),
    ("lightpink", [0xff, 0xb6, 0xc1]),
    ("lightsalmon", [0xff, 0xa0, 0x7a]),
    ("lightseagreen", [0x20, 0xb2, 0xaa]),
    ("lightskyblue", [0x87, 0xce, 0xfa]),
    ("lightslategray", [0x77, 0x88, 0x99]),
    ("lightslategrey", [0x77, 0x88, 0x99]),
    ("lightsteelblue", [0xb0, 0xc4, 0xde]),
    ("lightyellow", [0xff, 0xff, 0xe0]),
    ("lime", [0x00, 0xff, 0x00]),
    ("limegreen", [0x32, 0xcd, 0x32]),
    ("linen", [0xfa, 0xf0, 0xe6]),
    ("magenta", [0xff, 0x00, 0xff]),
    ("maroon", [0x80, 0x00, 0x00]),
    ("mediumaquamarine", [0x66, 0xcd, 0xaa]),
    ("mediumblue", [0x00, 0x00, 0xcd]),
    ("mediumorchid", [0xba, 0x55, 0xd3]),
    ("mediumpurple", [0x93, 0x70, 0xdb]),
    ("mediumseagreen", [0x3c, 0xb3, 0x71]),
    ("mediumslateblue", [0x7b, 0x68, 0xee]),
    ("mediumspringgreen", [0x00, 0xfa, 0x9a]),
    ("mediumturquoise", [0x48, 0xd1, 0xcc]),
    ("mediumvioletred", [0xc7, 0x15, 0x85]),
    ("midnightblue", [0x19, 0x19, 0x70]),
    ("mintcream", [0xf5, 0xff, 0xfa]),
    ("mistyrose", [0xff, 0xe4, 0xe1]),
    ("moccasin", [0xff, 0xe4, 0xb5]),
    ("navajowhite", [0xff, 0xde, 0xad]),
    ("navy", [0x00, 0x00, 0x80]),
    ("oldlace", [0xfd, 0xf5, 0xe6]),
    ("olive", [0x80, 0x80, 0x00]),
    ("olivedrab", [0x6b, 0x8e, 0x23]),
    ("orange", [0xff, 0xa5, 0x00]),
    ("orangered", [0xff, 0x45, 0x00]),
    ("orchid", [0xda, 0x70, 0xd6]),
    ("palegoldenrod", [0xee, 0xe8, 0xaa]),
    ("palegreen", [0x98, 0xfb, 0x98]),
    ("paleturquoise", [0xaf, 0xee, 0xee]),
    ("palevioletred", [0xdb, 0x70, 0x93]),
    ("papayawhip", [0xff, 0xef, 0xd5]),
    ("peachpuff", [0xff, 0xda, 0xb9]),
    ("peru", [0xcd, 0x85, 0x3f]),
    ("pink", [0xff, 0xc0, 0xcb]),
    ("plum", [0xdd, 0xa0, 0xdd]),
    ("powderblue", [0xb0, 0xe0, 0xe6]),
    ("purple", [0x80, 0x00, 0x80]),
    ("rebeccapurple", [0x66, 0x33, 0x99]),
    ("red", [0xff, 0x00, 0x00]),
    ("rosybrown", [0xbc, 0x8f, 0x8f]),
    ("royalblue", [0x41, 0x69, 0xe1]),
    ("saddlebrown", [0x8b, 0x45, 0x13]),
    ("salmon", [0xfa, 0x80, 0x72]),
    ("sandybrown", [0xf4, 0xa4, 0x60]),
    ("seagreen", [0x2e, 0x8b, 0x57]),
    ("seashell", [0xff, 0xf5, 0xee]),
    ("sienna", [0xa0, 0x52, 0x2d]),
    ("silver", [0xc0, 0xc0, 0xc0]),
    ("skyblue", [0x87, 0xce, 0xeb]),
    ("slateblue", [0x6a, 0x5a, 0xcd]),
    ("slategray", [0x70, 0x80, 0x90]),
    ("slategrey", [0x70, 0x80, 0x90]),
    ("snow", [0xff, 0xfa, 0xfa]),
    ("springgreen", [0x00, 0xff, 0x7f]),
    ("steelblue", [0x46, 0x82, 0xb4]),
    ("tan", [0xd2, 0xb4, 0x8c]),
    ("teal", [0x00, 0x80, 0x80]),
    ("thistle", [0xd8, 0xbf, 0xd8]),
    ("tomato", [0xff, 0x63, 0x47]),
    ("turquoise", [0x40, 0xe0, 0xd0]),
    ("violet", [0xee, 0x82, 0xee]),
    ("wheat", [0xf5, 0xde, 0xb3]),
    ("white", [0xff, 0xff, 0xff]),
    ("whitesmoke", [0xf5, 0xf5, 0xf5]),
    ("yellow", [0xff, 0xff, 0x00]),
    ("yellowgreen", [0x9a, 0xcd, 0x32]),
];
