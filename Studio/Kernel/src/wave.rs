//! One raster for both waveform shapes. Mirrored bands nest around a center line.
//! Standing bands stack from the foot
//! with the low end at the bottom, in proportions taken from the CDJ-3000.
use std::f32::consts::TAU;

const LOW: u32 = 0x146bf5ff;
const MID: u32 = 0xff8a21ff;
const HIGH: u32 = 0xd9e1ecff;
const BLACK: u32 = 0x000000ff;
const STACK: [f64; 3] = [0.49, 0.32, 0.25];
const TALL: f64 = 54.;
pub(crate) const INKS: [[f32; 3]; 3] = [[20., 107., 245.], [255., 138., 33.], [217., 225., 236.]];
const COARSE: f64 = 0.04;
const FINE: f64 = 0.004;
const SAG: f64 = 0.35;
const BLEND: f64 = 5.;
const HOLD: usize = 6;
const FALL: f32 = 5.;
const EDGE: f32 = 6.;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Raster {
    pub stride: usize,
    pub width: usize,
    pub rows: usize,
    pub foot: usize,
    pub unit: f64,
    pub base: f64,
    pub step: f64,
    pub rate: f64,
    pub mirrored: bool,
}

struct Pen {
    sag: f32,
    reach: usize,
    blend: usize,
}

impl Raster {
    fn pen(&self) -> Option<Pen> {
        let pace = self.step / self.rate;
        if !self.mirrored || pace >= COARSE {
            return None;
        }
        let far = (pace / FINE).max(1.);
        let sag = SAG * far * far;
        let reach = ((255. * self.unit / sag).sqrt().ceil() as usize).clamp(1, 28);
        Some(Pen { sag: sag as f32, reach, blend: (BLEND / far).round() as usize })
    }

    pub fn margin(&self) -> f64 {
        self.pen().map_or(0., |pen| pen.pad() as f64 * self.step) + 2.
    }
}

impl Pen {
    fn pad(&self) -> usize {
        2 * self.reach + self.blend + 2
    }
}

struct Limits {
    top: Vec<u16>,
    mid: Vec<u16>,
    inner: Vec<u16>,
}

fn span(count: usize, at: f64, step: f64) -> std::ops::Range<usize> {
    if step < 1. {
        let k = (at + step * 0.5).floor();
        return if k < 0. || k >= count as f64 { 0..0 } else { k as usize..k as usize + 1 };
    }
    let a = ((at - 0.5).ceil().max(0.) as usize).min(count);
    a..((at + step - 0.5).ceil().max(0.) as usize).clamp(a, count)
}

fn peak(bins: &[u8]) -> [f64; 3] {
    let mut best = [0usize; 3];
    for bin in bins.chunks_exact(3) {
        let inner = bin[2] as usize;
        let mid = inner + bin[1] as usize;
        let top = mid + bin[0] as usize;
        if top > best[0] {
            best = [top, mid, inner];
        }
    }
    best.map(|v| v as f64)
}

fn stack(bins: &[u8]) -> [f64; 3] {
    let mut best = [0.; 3];
    for bin in bins.chunks_exact(3) {
        let low = bin[0] as f64 * STACK[0];
        let mid = low + bin[1] as f64 * STACK[1];
        let top = mid + bin[2] as f64 * STACK[2];
        if top > best[0] {
            best = [top, mid, low];
        }
    }
    best
}

fn limits(bins: &[u8], raster: &Raster) -> Limits {
    let mut out = Limits {
        top: vec![0; raster.width],
        mid: vec![0; raster.width],
        inner: vec![0; raster.width],
    };
    let count = bins.len() / 3;
    for i in 0..raster.width {
        let part = span(count, raster.base + i as f64 * raster.step, raster.step);
        let part = &bins[3 * part.start..3 * part.end];
        let (column, most) = if raster.mirrored { (peak(part), 255.) } else { (stack(part), TALL) };
        let fit = most / column[0].max(most);
        let [top, mid, inner] = column.map(|v| (v * fit * raster.unit + 0.5) as u16);
        (out.top[i], out.mid[i], out.inner[i]) = (top, mid, inner);
    }
    out
}

fn paint(out: &mut [u32], raster: &Raster, limits: &Limits) {
    let Raster { stride, width, rows, foot, mirrored, .. } = *raster;
    let room = if mirrored { foot.min(rows - foot) } else { rows - foot };
    let tallest = limits.top.iter().copied().max().unwrap_or(0) as usize;
    let [outer, mid, inner, black] = if mirrored { [LOW, MID, HIGH, BLACK] } else { [HIGH, MID, LOW, BLACK] }.map(u32::to_be);
    for y in 0..room.min(tallest) {
        let above = (rows - foot - 1 - y) * stride;
        let line = y as u16;
        for (((pixel, &top), &middle), &core) in
            out[above..above + width].iter_mut().zip(&limits.top).zip(&limits.mid).zip(&limits.inner)
        {
            let ground = if top > line { outer } else { black };
            let body = if middle > line { mid } else { ground };
            *pixel = if core > line { inner } else { body };
        }
        if mirrored {
            out.copy_within(above..above + width, (rows - foot + y) * stride);
        }
    }
}

struct Outline {
    top: Vec<f32>,
    sums: Vec<[f32; 3]>,
}

struct Shape {
    top: Vec<f32>,
    mid: Vec<f32>,
    inner: Vec<f32>,
}

fn columns(bins: &[u8], raster: &Raster, pad: usize) -> Outline {
    let count = bins.len() / 3;
    let nest = |bin: &[u8]| {
        let (low, mid, high) = (bin[0] as f32, bin[1] as f32, bin[2] as f32);
        [low + mid + high, mid + high, high]
    };
    let one = |k: f64| if k < 0. || k >= count as f64 { [0.; 3] } else { nest(&bins[3 * k as usize..]) };
    let wide = raster.width + 2 * pad;
    let mut out = Outline { top: vec![0.; wide], sums: vec![[0.; 3]; wide] };
    for (i, (top, sum)) in out.top.iter_mut().zip(&mut out.sums).enumerate() {
        let at = raster.base + (i as f64 - pad as f64) * raster.step;
        if raster.step < 1. {
            let place = at + raster.step * 0.5 - 0.5;
            let (first, part) = (place.floor(), (place - place.floor()) as f32);
            let (a, b) = (one(first), one(first + 1.));
            *sum = std::array::from_fn(|j| a[j] + (b[j] - a[j]) * part);
            *top = sum[0].min(255.);
            continue;
        }
        let part = span(count, at, raster.step);
        for bin in bins[3 * part.start..3 * part.end].chunks_exact(3) {
            let value = nest(bin);
            *top = top.max(value[0]);
            for (sum, value) in sum.iter_mut().zip(value) {
                *sum += value;
            }
        }
        *top = top.min(255.);
    }
    let unit = raster.unit as f32;
    out.top.iter_mut().for_each(|top| *top *= unit);
    out
}

fn bridge(tall: &[f32], pen: &Pen) -> Vec<f32> {
    let mut wide = tall.to_vec();
    let steps = 1..=pen.reach.min(tall.len() - 1);
    for k in steps.clone() {
        let sag = pen.sag * (k * k) as f32;
        wide[k..].iter_mut().zip(tall).for_each(|(w, h)| *w = w.max(h - sag));
        wide.iter_mut().zip(&tall[k..]).for_each(|(w, h)| *w = w.max(h - sag));
    }
    let mut out = wide.clone();
    for k in steps {
        let sag = pen.sag * (k * k) as f32;
        out[k..].iter_mut().zip(&wide).for_each(|(o, w)| *o = o.min(w + sag));
        out.iter_mut().zip(&wide[k..]).for_each(|(o, w)| *o = o.min(w + sag));
    }
    let mut held = tall.to_vec();
    for k in 1..=HOLD.min(tall.len() - 1) {
        held[k..].iter_mut().zip(tall).for_each(|(o, h)| *o = o.max(*h));
    }
    let mut last = 0f32;
    for (out, held) in out.iter_mut().zip(held) {
        last = held.max(last - FALL);
        *out = out.min(last);
    }
    out
}

fn hits(top: &[f32], total: &[[f32; 3]], share: f32, blend: usize) -> Vec<bool> {
    let count = top.len();
    let mut rise = vec![0f32; count];
    for i in blend.max(1)..count - blend {
        for j in 1..3 {
            let before = (total[i][j] - total[i - blend][j]) * share;
            let after = (total[i + blend][j] - total[i][j]) * share;
            if after > before * 1.7 + 3. {
                rise[i] = rise[i].max(after - before);
            }
        }
        if top[i] > top[i - 1] * 1.5 + 5. {
            rise[i] = rise[i].max(200.);
        }
    }
    let first = |i: usize| rise[i - blend..i].iter().all(|r| *r < rise[i]) && rise[i + 1..=i + blend].iter().all(|r| *r <= rise[i]);
    (0..count).map(|i| rise[i] > 0. && i >= blend && i + blend < count && first(i)).collect()
}

fn clean(bins: &[u8], raster: &Raster, pen: &Pen) -> Shape {
    let pad = pen.pad();
    let Outline { top, sums } = columns(bins, raster, pad);
    let top = bridge(&top, pen);
    let count = top.len();
    let mut total = vec![[0f32; 3]; count + 1];
    for (i, sum) in sums.iter().enumerate() {
        total[i + 1] = std::array::from_fn(|j| total[i][j] + sum[j]);
    }
    let share = raster.unit as f32 / (pen.blend.max(1) as f64 * raster.step.max(1.)) as f32;
    let hits = hits(&top, &total, share, pen.blend);
    let mut room = vec![0; count];
    let mut run = pen.blend;
    for (room, hit) in room.iter_mut().zip(&hits) {
        run = if *hit { 0 } else { (run + 1).min(pen.blend) };
        *room = run;
    }
    run = pen.blend;
    for (room, hit) in room.iter_mut().zip(&hits).rev() {
        *room = run.min(*room);
        run = if *hit { 0 } else { (run + 1).min(pen.blend) };
    }
    let part = |i: usize, j: usize| {
        let around = |half: usize, j: usize| total[i + half + 1][j] - total[i - half][j];
        let [some, all] = [j, 0].map(|j| around(room[i], j) + around(room[i] / 2, j));
        if all > 0. { (some / all).clamp(0., 1.) } else { 0. }
    };
    let columns = pad - 1..pad + raster.width + 1;
    Shape {
        mid: columns.clone().map(|i| top[i] * part(i, 1)).collect(),
        inner: columns.clone().map(|i| top[i] * part(i, 2)).collect(),
        top: top[columns].to_vec(),
    }
}

fn ramps(heights: &[f32]) -> Vec<[f32; 2]> {
    let ramp = |near: &[f32]| {
        let (left, here, right) = ((near[0] + near[1]) * 0.5, near[1], (near[1] + near[2]) * 0.5);
        let high = left.max(right).clamp(here, here + EDGE * 0.5);
        let low = left.min(right).clamp((here - EDGE).max(0.), here);
        if high - low < 1. { [here + 0.5, 1.] } else { [high, 1. / (high - low)] }
    };
    heights.windows(3).map(|near| if near[1] > 0. { ramp(near) } else { [0., 1.] }).collect()
}

fn blend(out: &mut [u32], raster: &Raster, shape: &Shape, ghost: Option<(&[f32], u8)>) {
    let Raster { stride, width, rows, foot, .. } = *raster;
    let [top, mid, inner] = [&shape.top, &shape.mid, &shape.inner].map(|heights| ramps(heights));
    let (behind, gray) = ghost.map_or((vec![[0., 1.]; width], 0.), |(heights, gray)| (ramps(heights), gray as f32));
    let tallest = top.iter().chain(&behind).fold(0f32, |most, ramp| most.max(ramp[0])).ceil() as usize;
    for y in 0..foot.min(rows - foot).min(tallest) {
        let above = (rows - foot - 1 - y) * stride;
        let line = y as f32;
        let cover = |ramp: &[f32; 2]| ((ramp[0] - line) * ramp[1]).clamp(0., 1.);
        for ((((pixel, top), mid), inner), behind) in out[above..above + width].iter_mut().zip(&top).zip(&mid).zip(&inner).zip(&behind) {
            let (top, mid, inner, back) = (cover(top), cover(mid), cover(inner), cover(behind) * gray);
            let [r, g, b] = std::array::from_fn(|j| {
                let ink = back + (INKS[0][j] - back) * top;
                let ink = ink + (INKS[1][j] - ink) * mid;
                (ink + (INKS[2][j] - ink) * inner + 0.5) as u32
            });
            *pixel = (r << 24 | g << 16 | b << 8 | 255).to_be();
        }
        out.copy_within(above..above + width, (rows - foot + y) * stride);
    }
}

fn sane(raster: &Raster) -> bool {
    raster.width > 0
        && raster.width <= raster.stride
        && (1..=2048).contains(&raster.rows)
        && raster.foot <= raster.rows
        && [raster.unit, raster.base, raster.step, raster.rate].iter().all(|v| v.is_finite())
        && raster.unit > 0.
        && raster.step > 0.
        && raster.rate > 0.
}

fn silhouette(out: &mut [u32], raster: &Raster, top: &[u16], gray: u8) {
    let Raster { stride, width, rows, foot, mirrored, .. } = *raster;
    let room = if mirrored { foot.min(rows - foot) } else { rows - foot };
    let ink = u32::from_be_bytes([gray, gray, gray, 255]).to_be();
    let tallest = top.iter().copied().max().unwrap_or(0) as usize;
    for y in 0..room.min(tallest) {
        let above = (rows - foot - 1 - y) * stride;
        for (pixel, top) in out[above..above + width].iter_mut().zip(top) {
            if *top > y as u16 && *pixel == BLACK.to_be() {
                *pixel = ink;
            }
        }
        if mirrored {
            out.copy_within(above..above + width, (rows - foot + y) * stride);
        }
    }
}

pub(crate) fn shaded(out: &mut [u32], raster: &Raster, bins: &[u8], shade: impl Fn(&[u8], &Raster) -> (Vec<u8>, Raster), gray: u8) -> bool {
    if !sane(raster) || out.len() < raster.stride * raster.rows || bins.len() < 3 {
        return false;
    }
    let (left, window) = shade(bins, raster);
    if let Some(pen) = raster.pen() {
        let ghost = (gray > 0).then(|| bridge(&columns(bins, raster, pen.pad()).top, &pen));
        let ghost = ghost.as_ref().map(|top| (&top[pen.pad() - 1..pen.pad() + raster.width + 1], gray));
        blend(out, raster, &clean(&left, &window, &pen), ghost);
        return true;
    }
    paint(out, raster, &limits(&left, &window));
    if gray > 0 {
        silhouette(out, raster, &limits(bins, raster).top, gray);
    }
    true
}

/// # Safety
/// Pixels holds stride * rows RGBX words and bins holds count triplets.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_wave(pixels: *mut u32, raster: *const Raster, bins: *const u8, count: usize) -> bool {
    if pixels.is_null() || raster.is_null() || bins.is_null() || !(1..=400_000_000).contains(&count) {
        return false;
    }
    let raster = *raster;
    if !sane(&raster) {
        return false;
    }
    std::panic::catch_unwind(|| {
        let out = std::slice::from_raw_parts_mut(pixels, raster.stride * raster.rows);
        let bins = std::slice::from_raw_parts(bins, count * 3);
        match raster.pen() {
            Some(pen) => blend(out, &raster, &clean(bins, &raster, &pen), None),
            None => paint(out, &raster, &limits(bins, &raster)),
        }
        true
    })
    .unwrap_or(false)
}

fn passage(out: &mut [f32], rate: f32, beat: f32, drop: f32) {
    let mut seed = 0x2545f491u32;
    let mut last = 0.;
    for (i, value) in out.iter_mut().enumerate() {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        let noise = seed as f32 / u32::MAX as f32 * 2. - 1.;
        let hiss = noise - last;
        last = noise;
        let at = i as f32 / rate;
        let hat = hiss * (-(((at - drop) / beat * 2.).rem_euclid(1.) * beat * 0.5) * 38.).exp();
        if at < drop {
            let swell = 0.4 + 0.6 * at / drop;
            *value = swell * (0.09 * (TAU * 220. * at).sin() + 0.06 * (TAU * 660. * at).sin()) + 0.03 * hat;
            continue;
        }
        let beats = (at - drop) / beat;
        let hit = |every: f32, from: f32| {
            let phase = (beats - from).rem_euclid(every);
            if beats < from { f32::MAX } else { phase * beat }
        };
        let kick = [0., 2.5].map(|from| {
            let t = hit(4., from);
            if t > 1. { 0. } else { (TAU * (48. * t + 5. * (1. - (-t * 34.).exp()))).sin() * (-t * 9.).exp() }
        });
        let snare = hit(2., 1.);
        let crack = if snare > 1. { 0. } else { (noise * 0.75 + (TAU * 190. * snare).sin() * 0.6) * (-snare * 17.).exp() };
        let bass = (TAU * 55. * at).sin() * 0.26 + (TAU * 330. * at).sin() * 0.07;
        *value = 0.95 * (kick[0] + kick[1]) + 0.72 * crack + bass + 0.12 * hat;
    }
}

/// # Safety
/// Out holds count writable floats.
#[no_mangle]
pub unsafe extern "C" fn nu_studio_passage(out: *mut f32, count: usize, rate: f64, beat: f64, drop: f64) {
    if out.is_null() || count > 4_000_000 || !(8000.0..=192000.0).contains(&rate) || beat <= 0. || drop <= 0. {
        return;
    }
    passage(std::slice::from_raw_parts_mut(out, count), rate as f32, beat as f32, drop as f32);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raster(width: usize, rows: usize, foot: usize, step: f64, mirrored: bool) -> Raster {
        Raster { stride: width + 3, width, rows, foot, unit: 20. / 255., base: 0., step, rate: 1., mirrored }
    }

    fn draw(raster: &Raster, bins: &[u8]) -> Vec<u32> {
        let mut out = vec![0; raster.stride * raster.rows];
        assert!(unsafe { nu_studio_wave(out.as_mut_ptr(), raster, bins.as_ptr(), bins.len() / 3) });
        out
    }

    fn column(out: &[u32], raster: &Raster, x: usize) -> Vec<u32> {
        (0..raster.rows).map(|y| u32::from_be(out[y * raster.stride + x])).filter(|p| p >> 8 != 0).collect()
    }

    fn lit(out: &[u32], raster: &Raster, x: usize) -> Vec<usize> {
        (0..raster.rows).filter(|y| u32::from_be(out[y * raster.stride + x]) >> 8 != 0).collect()
    }

    #[test]
    fn standing_bands_stack_low_mid_high_from_the_foot() {
        let bins = [40, 25, 40, 0, 0, 0, 20, 0, 0, 0, 50, 20];
        let standing = Raster { unit: 1., ..raster(4, 70, 5, 1., false) };
        let out = draw(&standing, &bins);
        assert_eq!(column(&out, &standing, 0), [[HIGH; 10].as_slice(), &[MID; 8], &[LOW; 20]].concat());
        assert_eq!(lit(&out, &standing, 0), (27..65).collect::<Vec<_>>());
        assert!(lit(&out, &standing, 1).is_empty());
        assert_eq!(column(&out, &standing, 2), [LOW; 10]);
        assert_eq!(column(&out, &standing, 3), [[HIGH; 5].as_slice(), &[MID; 16]].concat());
    }

    #[test]
    fn mirrored_bands_nest_with_the_high_end_at_the_center() {
        let bins = [102, 51, 102, 0, 0, 0];
        let whole = raster(2, 50, 25, 1., true);
        let out = draw(&whole, &bins);
        assert_eq!(lit(&out, &whole, 0), (5..45).collect::<Vec<_>>());
        let side = [[LOW; 8].as_slice(), &[MID; 4], &[HIGH; 8]].concat();
        assert_eq!(column(&out, &whole, 0), [side.clone(), side.into_iter().rev().collect()].concat());
        assert!(lit(&out, &whole, 1).is_empty());
    }

    #[test]
    fn a_coarse_mirrored_column_keeps_its_loudest_bin() {
        let mut bins = vec![10; 3 * 64];
        bins[3 * 37..3 * 38].copy_from_slice(&[0, 0, 255]);
        let whole = raster(8, 50, 25, 8., true);
        let out = draw(&whole, &bins);
        assert_eq!(column(&out, &whole, 4), [HIGH; 40]);
        assert!((0..8).filter(|&x| x != 4).all(|x| lit(&out, &whole, x).len() == 4));
    }

    #[test]
    fn a_standing_wave_keeps_a_fixed_scale_and_real_columns() {
        let mut bins = [20u8, 10, 10].repeat(200);
        bins.extend([60u8, 30, 20].repeat(200));
        bins[3 * 100..3 * 101].copy_from_slice(&[0, 0, 160]);
        let standing = Raster { unit: 0.5, ..raster(40, 50, 5, 10., false) };
        let out = draw(&standing, &bins);
        let tall: Vec<_> = (0..40).map(|x| lit(&out, &standing, x).len()).collect();
        assert!(tall[..20].iter().enumerate().all(|(x, h)| *h == if x == 10 { 20 } else { 8 }), "{tall:?}");
        assert!(tall[20..].iter().all(|h| *h == 22), "{tall:?}");
        assert_eq!(column(&out, &standing, 10), [HIGH; 20]);
        let loud = draw(&standing, &[255u8; 1200]);
        assert_eq!(column(&loud, &standing, 3), [[HIGH; 6].as_slice(), &[MID; 9], &[LOW; 12]].concat());
    }

    #[test]
    fn stays_inside_the_picture_and_the_track() {
        for (base, step) in [(-900., 2.), (-3., 0.1), (61., 0.5), (5000., 9.), (0., 64.)] {
            for (mirrored, rate) in [(false, 1.), (true, 1.), (true, 4410.), (true, 200.)] {
                for foot in [0, 1, 20, 40] {
                    let r = Raster { base, rate, unit: 9., ..raster(33, 40, foot, step, mirrored) };
                    let out = draw(&r, &[255; 3 * 64]);
                    assert!((0..40).all(|y| out[y * 36 + 33..y * 36 + 36] == [0; 3]));
                }
            }
        }
        let bad = raster(8, 40, 41, 1., false);
        assert!(!unsafe { nu_studio_wave([0u32; 440].as_mut_ptr(), &bad, [0u8; 3].as_ptr(), 1) });
    }

    fn near(width: usize, step: f64, base: f64) -> Raster {
        Raster { stride: width, width, rows: 190, foot: 95, unit: 85. / 255., base, step, rate: 4410., mirrored: true }
    }

    fn green(out: &[u32], raster: &Raster, x: usize) -> Vec<u32> {
        (0..raster.foot).map(|y| u32::from_be(out[y * raster.stride + x]) >> 16 & 255).collect()
    }

    fn tall(out: &[u32], raster: &Raster, x: usize) -> f64 {
        green(out, raster, x).iter().map(|v| *v as f64 / 107.).map(|v| v.min(1.)).sum()
    }

    fn bass(count: usize, from: usize) -> Vec<u8> {
        (0..count)
            .flat_map(|i| if i < from { [0; 3] } else { [(220. * (TAU * 50. * (i - from) as f32 / 4410.).cos().abs()) as u8, 0, 0] })
            .collect()
    }

    #[test]
    fn a_kick_is_one_body_with_its_real_peaks_and_an_exact_start() {
        let bins = bass(8000, 3040);
        let view = near(1000, 7.6, 0.);
        let out = draw(&view, &bins);
        let before = {
            let hard = Raster { rate: 1., ..view };
            let out = draw(&hard, &bins);
            (0..1000).map(|x| tall(&out, &hard, x)).collect::<Vec<_>>()
        };
        let after: Vec<_> = (0..1000).map(|x| tall(&out, &view, x)).collect();
        assert!(after[..399].iter().all(|h| *h == 0.) && after[399] < 4. && after[400] > 70., "{:?}", &after[396..403]);
        let lost = after.iter().zip(&before).skip(400).map(|(a, b)| b - a).collect::<Vec<_>>();
        assert!(lost[0] < 3.5 && lost[1..].iter().all(|l| *l < 1.5), "{} {:?}", lost[0], lost[1..].iter().fold(0f64, |m, v| m.max(*v)));
        let (teeth, body) = (&before[410..990], &after[410..990]);
        let spread = |part: &[f64]| part.iter().fold(0f64, |m, v| m.max(*v)) - part.iter().fold(999f64, |m, v| m.min(*v));
        assert!(spread(teeth) > 40. && spread(body) < 5., "{} {}", spread(teeth), spread(body));
        assert!(body.iter().all(|h| *h < 74.5));
    }

    #[test]
    fn a_hit_under_a_held_bass_starts_where_it_starts() {
        let mut bins = bass(8000, 0);
        for (i, bin) in bins.chunks_exact_mut(3).enumerate().skip(3040).take(900) {
            let fade = (-((i - 3040) as f32) / 300.).exp();
            (bin[1], bin[2]) = ((60. * fade) as u8, (120. * fade) as u8);
        }
        let view = near(1000, 7.6, 0.);
        let out = draw(&view, &bins);
        let bright = |x: usize| green(&out, &view, x).iter().filter(|v| **v > 200).count();
        assert!((300..400).all(|x| bright(x) == 0), "{}", bright(399));
        assert!(bright(400) > 15 && bright(410) > 15 && bright(560) < 6, "{} {}", bright(400), bright(410));
    }

    #[test]
    fn neighboring_tiles_draw_the_same_columns() {
        let bins: Vec<u8> = (0..9000 * 3).map(|i: usize| (i.wrapping_mul(2654435761) >> 13) as u8 / 3).collect();
        for step in [0.25, 2., 8., 40.] {
            let (left, right) = (near(200, step, 100. * step), near(200, step, 200. * step));
            let (a, b) = (draw(&left, &bins), draw(&right, &bins));
            for y in 0..190 {
                assert_eq!(a[y * 200 + 100..y * 200 + 200], b[y * 200..y * 200 + 100], "{step} {y}");
            }
        }
    }

    #[test]
    fn turned_down_stems_leave_a_gray_body() {
        let bins = bass(8000, 0);
        let view = near(200, 7.6, 1000.);
        let mut out = vec![0; view.stride * view.rows];
        assert!(shaded(&mut out, &view, &bins, |bins, raster| (vec![0; bins.len()], *raster), 58));
        assert_eq!(u32::from_be(out[94 * 200 + 50]), 0x3a3a3aff);
        assert_eq!(out[94 * 200 + 50], out[95 * 200 + 50]);
        assert!(green(&out, &view, 50).iter().all(|v| *v <= 58));
    }

    #[test]
    fn far_out_every_column_stays_as_it_was() {
        let bins = bass(8000, 100);
        let far = Raster { rate: 68.9, ..near(300, 3., 0.) };
        let mut plain = vec![0; far.stride * far.rows];
        paint(&mut plain, &far, &limits(&bins, &far));
        assert_eq!(draw(&far, &bins), plain);
    }

    #[test]
    fn the_passage_has_a_quiet_start_and_a_loud_drop() {
        let mut out = vec![0.; 44_100];
        unsafe { nu_studio_passage(out.as_mut_ptr(), out.len(), 22_050., 0.4, 0.5) };
        let loud = |part: &[f32]| part.iter().fold(0f32, |a, b| a.max(b.abs()));
        let (quiet, drop) = out.split_at(11_025);
        assert!(out.iter().all(|v| v.is_finite() && v.abs() < 2.));
        assert!(loud(quiet) > 0.05 && loud(drop) > 4. * loud(quiet));
    }
}
