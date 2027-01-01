use std::collections::HashMap;

pub type Ink = [f32; 4];
pub const INK: Ink = [0.96, 0.96, 0.96, 1.];
pub const PINK: Ink = [1., 0.18, 0.66, 1.];
pub const BLUE: Ink = [0.188, 0.353, 1., 1.];
pub const MEMORY_BLUE: Ink = [0., 0.314, 0.973, 1.];
pub const BLACK: Ink = [0., 0., 0., 1.];

pub const fn gray(v: f32) -> Ink {
    [v, v, v, 1.]
}
pub fn mix(a: Ink, b: Ink, k: f64) -> Ink {
    let k = k.clamp(0., 1.) as f32;
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * k)
}
pub fn fade(ink: Ink, alpha: f64) -> Ink {
    [ink[0], ink[1], ink[2], ink[3] * alpha.clamp(0., 1.) as f32]
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quad {
    pub area: [f32; 4],
    pub cut: [f32; 4],
    pub fill: Ink,
    pub line: Ink,
    pub shape: [f32; 4],
    pub wipe: [f32; 4],
}
impl Quad {
    pub fn round(&mut self, radius: f64) -> &mut Self {
        self.shape[0] = radius as f32;
        self
    }
    pub fn edge(&mut self, ink: Ink, width: f64) -> &mut Self {
        self.line = ink;
        self.shape[1] = width as f32;
        self
    }
    pub fn dash(&mut self, step: f64) -> &mut Self {
        self.wipe[2] = step as f32;
        self
    }
    pub fn wipe(&mut self, from: f64, to: f64) -> &mut Self {
        (self.wipe[0], self.wipe[1]) = (from as f32, to as f32);
        self
    }
}

pub const BOX: f32 = 0.;
pub const TEXT: f32 = 1.;
pub const COVER: f32 = 2.;
pub const MARK: f32 = 3.;
pub const SLANT: f32 = 4.;
pub const BOWL: f32 = 5.;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Glyph {
    pub id: u64,
    pub cut: [f32; 4],
    pub size: [f32; 2],
    pub left: f32,
    pub base: f32,
    pub advance: f32,
    pub spare: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    pub brand: bool,
    pub icon: bool,
    pub native: bool,
    pub size: f64,
    pub weight: u32,
    pub track: f64,
}
impl Type {
    pub const fn kind(self) -> u32 {
        self.brand as u32 | (self.icon as u32) << 1 | (self.native as u32) << 2
    }
    pub const fn native(self) -> Self {
        Type { native: true, ..self }
    }
}
pub const fn brand(size: f64) -> Type {
    Type { brand: true, icon: false, native: false, size, weight: 500, track: 0. }
}
pub const fn text(size: f64, weight: u32) -> Type {
    Type { brand: false, icon: false, native: false, size, weight, track: 0. }
}
pub const fn icon(size: f64) -> Type {
    Type { brand: false, icon: true, native: false, size, weight: 600, track: 0. }
}

pub struct Word {
    pub id: u64,
    pub text: String,
    pub face: Type,
}

#[derive(Default)]
pub struct Pen {
    pub quads: Vec<Quad>,
    pub glyphs: HashMap<u64, Glyph>,
    pub missing: Vec<Word>,
    pub scale: f64,
    pub unit: f64,
}

fn name(text: &str, face: Type) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let tail = [face.kind() as u64, (face.size * 16.).round() as u64, face.weight as u64, (face.track * 256.) as i64 as u64];
    for byte in text.bytes().chain(tail.iter().flat_map(|v| v.to_le_bytes())) {
        hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01b3);
    }
    hash
}

impl Pen {
    pub fn px(&self, v: f64) -> f64 {
        (v * self.scale).round() / self.scale
    }
    pub fn clear(&mut self) {
        self.glyphs.clear();
        self.missing.clear();
    }
    pub fn add(&mut self, kind: f32, x: f64, y: f64, w: f64, h: f64, fill: Ink) -> &mut Quad {
        self.quads.push(Quad { area: [x as f32, y as f32, w as f32, h as f32], fill, shape: [0., 0., kind, 0.], ..Quad::default() });
        self.quads.last_mut().unwrap()
    }
    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, fill: Ink) -> &mut Quad {
        self.add(BOX, x, y, w, h, fill)
    }
    pub fn rule(&mut self, x: f64, y: f64, w: f64, fill: Ink) -> &mut Quad {
        let thin = 1f64.max((self.scale * 0.5).round() / self.scale * 2.);
        let y = self.px(y);
        self.add(BOX, x, y, w, thin, fill)
    }
    pub fn stem(&mut self, x: f64, y: f64, h: f64, thick: f64, fill: Ink) -> &mut Quad {
        self.add(BOX, x - thick / 2., y, thick, h, fill)
    }
    pub fn mark(&mut self, x: f64, y: f64, side: f64, fill: Ink) -> &mut Quad {
        self.add(MARK, x - side / 2., y, side, side * 0.7, fill)
    }
    pub fn cover(&mut self, x: f64, y: f64, w: f64, h: f64, layer: usize, alpha: f64, white: f64, gray: f64) -> &mut Quad {
        let part = (w / h.max(0.01)).min(1.) as f32;
        let quad = self.add(COVER, x, y, w, h, [1., 1., 1., alpha as f32]);
        quad.cut = [0.5 - part / 2., 0., 0.5 + part / 2., 1.];
        quad.shape[3] = layer as f32;
        (quad.wipe[2], quad.wipe[3]) = (white as f32, gray as f32);
        quad
    }
    pub fn glyph(&mut self, text: &str, face: Type) -> Option<Glyph> {
        let capitals = (face.brand && text.contains(char::is_lowercase)).then(|| text.to_uppercase());
        let text = capitals.as_deref().unwrap_or(text);
        let id = name(text, face);
        let found = self.glyphs.get(&id).copied();
        if found.is_none() && !self.missing.iter().any(|word| word.id == id) {
            self.missing.push(Word { id, text: text.into(), face });
        }
        found
    }
    pub fn wide(&mut self, text: &str, face: Type) -> f64 {
        self.glyph(text, face).map_or(0., |g| g.advance as f64)
    }
    pub fn word(&mut self, text: &str, face: Type, x: f64, base: f64, side: f64, ink: Ink) -> Option<&mut Quad> {
        if ink[3] <= 0.002 || text.is_empty() {
            self.glyph(text, face);
            return None;
        }
        let g = self.glyph(text, face)?;
        let x = self.px(x - g.advance as f64 * side + g.left as f64);
        let y = self.px(base - g.base as f64);
        let quad = self.add(TEXT, x, y, g.size[0] as f64, g.size[1] as f64, ink);
        quad.cut = g.cut;
        Some(quad)
    }
    pub fn icon(&mut self, act: &str, size: f64, x: f64, y: f64, ink: Ink) {
        let Some(g) = self.glyph(act, icon(size)).filter(|g| ink[3] > 0.002 && g.size[0] > 0.) else { return };
        let (w, h) = (g.size[0] as f64, g.size[1] as f64);
        let (x, y) = (self.px(x - w / 2.), self.px(y - h / 2.));
        self.add(TEXT, x, y, w, h, ink).cut = g.cut;
    }
    pub fn flag(&mut self, x: f64, y: f64, side: f64, way: f64, rim: f64, ink: Ink) {
        for (side, y, ink) in [(side + rim * 3.4, y - rim * way, fade(BLACK, ink[3] as f64)), (side, y, ink)] {
            let tall = side * 0.7;
            self.mark(x, if way > 0. { y } else { y - tall }, side, ink).shape[3] = (way < 0.) as u8 as f32;
        }
    }
    pub fn count(&mut self, text: &str, face: Type, x: f64, base: f64, side: f64, ink: Ink) -> f64 {
        self.tight(text, face, x, base, side, ink, 0.)
    }
    pub fn tight(&mut self, text: &str, face: Type, x: f64, base: f64, side: f64, ink: Ink, tight: f64) -> f64 {
        let digit = (0..10).map(|d| self.wide(["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][d], face)).fold(0., f64::max);
        let each: Vec<(char, f64)> = text.chars().map(|c| {
            let own = self.wide(c.encode_utf8(&mut [0; 4]), face);
            (c, if c.is_ascii_digit() { lerp(digit, own, tight) } else { own })
        }).collect();
        let whole = each.iter().map(|e| e.1).sum::<f64>();
        let mut at = x - whole * side;
        for (c, step) in each {
            self.word(c.encode_utf8(&mut [0; 4]), face, at + step / 2., base, 0.5, ink);
            at += step;
        }
        whole
    }
}

pub fn seg(b: f64, from: f64, len: f64) -> f64 {
    ((b - from) / len).clamp(0., 1.)
}
pub fn hit(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    if x >= 1. { 1. } else { (1. - (-9. * x).exp2()) / (1. - (-9f64).exp2()) }
}
pub fn glide(x: f64) -> f64 {
    let x = x.clamp(0., 1.);
    x * x * x * (x * (x * 6. - 15.) + 10.)
}
pub fn lerp(a: f64, b: f64, k: f64) -> f64 {
    a + (b - a) * k
}
pub fn pulse(b: f64, at: f64, fall: f64) -> f64 {
    if b < at { 0. } else { (-(b - at) / fall).exp() }
}
