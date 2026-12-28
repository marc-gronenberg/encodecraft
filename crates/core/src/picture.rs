//! Decoded frames to the planes an encoder takes: rotation, scaling, chroma layout, bit depth and
//! range, all in one pass per plane.

use crate::source::{Colour, VideoTrack};
use crate::{Error, Result};
use craft_video::frame::VideoFrame;
use craft_video::frame::{ColorFamily, Plane, Samples};
use rayon::prelude::*;
use std::sync::atomic::{AtomicU64, Ordering};

/// Limited-range YCbCr, rows packed.
pub(crate) struct Planes {
    pub width: u32,
    pub height: u32,
    pub planes: [Vec<u16>; 3],
}

/// The layout an encoder wants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Target {
    pub width: u32,
    pub height: u32,
    /// log2 of the chroma subsampling down the picture; across it is always 1.
    pub chroma_y: u8,
    pub bits: u8,
}

struct Raster {
    width: usize,
    height: usize,
    data: Vec<u16>,
}

/// `v * gain + offset`, clamped to the target's bit depth.
#[derive(Clone, Copy, PartialEq)]
struct Levels {
    gain: f32,
    offset: f32,
    max: f32,
}

impl Levels {
    fn apply(self, v: f32) -> u16 {
        (v * self.gain + self.offset + 0.5).clamp(0.0, self.max) as u16
    }
}

fn raster(p: &Plane) -> Raster {
    let (width, height, stride) = (p.width() as usize, p.height() as usize, p.stride());
    let mut data = Vec::with_capacity(width * height);
    for y in 0..height {
        match p.samples() {
            Samples::U8(s) => data.extend(s[y * stride..][..width].iter().map(|&v| u16::from(v))),
            Samples::U16(s) => data.extend_from_slice(&s[y * stride..][..width]),
        }
    }
    Raster { width, height, data }
}

fn turned(r: Raster, turns: u8) -> Raster {
    let (w, h) = (r.width, r.height);
    let at = |x: usize, y: usize| r.data[y * w + x];
    match turns {
        1 => Raster { width: h, height: w, data: (0..w).flat_map(|y| (0..h).map(move |x| (y, h - 1 - x))).map(|(x, y)| at(x, y)).collect() },
        2 => Raster { width: w, height: h, data: r.data.iter().rev().copied().collect() },
        3 => Raster { width: h, height: w, data: (0..w).flat_map(|y| (0..h).map(move |x| (w - 1 - y, x))).map(|(x, y)| at(x, y)).collect() },
        _ => r,
    }
}

/// The source samples and weights behind each target sample along one axis.
struct Axis {
    spans: Vec<(usize, Vec<f32>)>,
}

impl Axis {
    /// `cosited` chroma sits on every 2^shift-th luma column; otherwise it is centred between them.
    fn new(from: usize, from_shift: u8, to: usize, to_shift: u8, ratio: f64, cosited: bool) -> Axis {
        let (fs, ts) = (f64::from(1u32 << from_shift), f64::from(1u32 << to_shift));
        let step = ts * ratio / fs;
        let reach = step.max(1.0);
        let spans = (0..to)
            .map(|i| {
                let luma = if cosited { i as f64 * ts + 0.5 } else { (i as f64 + 0.5) * ts } * ratio;
                let centre = if cosited { (luma - 0.5) / fs } else { luma / fs - 0.5 };
                let last = from as i64 - 1;
                let lo = ((centre - reach).floor() as i64 + 1).clamp(0, last);
                let hi = ((centre + reach).ceil() as i64 - 1).clamp(lo, last);
                let mut weights: Vec<f32> = (lo..=hi).map(|j| (1.0 - (j as f64 - centre).abs() / reach).max(0.0) as f32).collect();
                let sum: f32 = weights.iter().sum();
                if sum > 0.0 {
                    weights.iter_mut().for_each(|w| *w /= sum);
                } else if let Some(w) = weights.first_mut() {
                    *w = 1.0;
                }
                (lo as usize, weights)
            })
            .collect();
        Axis { spans }
    }

    fn is_identity(&self, from: usize) -> bool {
        self.spans.len() == from && self.spans.iter().enumerate().all(|(i, (lo, w))| w.get(i.wrapping_sub(*lo)).is_some_and(|w| *w > 0.9999))
    }
}

fn resample(src: &Raster, x: &Axis, y: &Axis, levels: Levels) -> Vec<u16> {
    let (width, height) = (x.spans.len(), y.spans.len());
    if x.is_identity(src.width) && y.is_identity(src.height) {
        if levels.gain == 1.0 && levels.offset == 0.0 {
            return src.data.clone();
        }
        return src.data.par_iter().with_min_len(1 << 16).map(|&v| levels.apply(f32::from(v))).collect();
    }
    let mut across = vec![0f32; width * src.height];
    across.par_chunks_mut(width).zip(src.data.par_chunks(src.width)).for_each(|(out, row)| {
        for (o, (lo, weights)) in out.iter_mut().zip(&x.spans) {
            *o = weights.iter().zip(&row[*lo..]).map(|(w, &v)| w * f32::from(v)).sum();
        }
    });
    let mut out = vec![0u16; width * height];
    out.par_chunks_mut(width).zip(&y.spans).for_each(|(out, (lo, weights))| {
        let mut sum = vec![0f32; width];
        for (w, row) in weights.iter().zip(across[lo * width..].chunks(width)) {
            for (s, v) in sum.iter_mut().zip(row) {
                *s += w * v;
            }
        }
        for (o, s) in out.iter_mut().zip(&sum) {
            *o = levels.apply(*s);
        }
    });
    out
}

/// Luma weights of red and blue for a matrix code point.
fn luma_weights(matrix: u8) -> (f32, f32) {
    match matrix {
        5 | 6 => (0.299, 0.114),
        9 => (0.2627, 0.0593),
        _ => (0.2126, 0.0722),
    }
}

/// Full-range RGB to full-range YCbCr at the same depth.
fn rgb_to_ycbcr(rgb: &[Raster], bits: u8, matrix: u8) -> Vec<Raster> {
    let (kr, kb) = luma_weights(matrix);
    let (half, max) = (f32::from(1u16 << (bits - 1)), ((1u32 << bits) - 1) as f32);
    let [r, g, b] = rgb else { return Vec::new() };
    let mut out: [Vec<u16>; 3] = std::array::from_fn(|_| Vec::with_capacity(r.data.len()));
    for ((&r, &g), &b) in r.data.iter().zip(&g.data).zip(&b.data) {
        let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
        let y = kr * r + (1.0 - kr - kb) * g + kb * b;
        let store = |v: f32| (v + 0.5).clamp(0.0, max) as u16;
        out[0].push(store(y));
        out[1].push(store((b - y) / (2.0 * (1.0 - kb)) + half));
        out[2].push(store((r - y) / (2.0 * (1.0 - kr)) + half));
    }
    out.into_iter().map(|data| Raster { width: r.width, height: r.height, data }).collect()
}

/// Limited-range 4:2:2 pictures of 8 bits as full-range RGBA.
pub(crate) fn rgba(p: &Planes, matrix: u8) -> Vec<u8> {
    let (kr, kb) = luma_weights(matrix);
    let kg = 1.0 - kr - kb;
    let (width, half) = (p.width as usize, p.width.div_ceil(2) as usize);
    let mut out = vec![255u8; width * p.height as usize * 4];
    let [y, u, v] = &p.planes;
    out.par_chunks_mut(width * 4).enumerate().for_each(|(row, out)| {
        let (y, u, v) = (&y[row * width..][..width], &u[row * half..][..half], &v[row * half..][..half]);
        for (x, pixel) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            // Chroma sits on the even columns; the odd ones are halfway to the next.
            let (at, next) = (x / 2, (x.div_ceil(2)).min(half - 1));
            let chroma = |c: &[u16]| (f32::from(c[at] + c[next]) / 2.0 - 128.0) * 255.0 / 224.0;
            let (luma, cb, cr) = ((f32::from(y[x]) - 16.0) * 255.0 / 219.0, chroma(u), chroma(v));
            let (r, b) = (luma + 2.0 * (1.0 - kr) * cr, luma + 2.0 * (1.0 - kb) * cb);
            let store = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
            pixel[..3].copy_from_slice(&[store(r), store((luma - kr * r - kb * b) / kg), store(b)]);
        }
    });
    out
}

/// The most a [`Preview`] measures.
const PREVIEW_SIZE: (u32, u32) = (480, 270);

/// A small picture for the eye: RGBA, 8 bits, rows packed. HDR is shown without tone mapping, so it looks flat.
pub struct Preview {
    /// Apart from every other picture's in this run of the program, so that a window knows a new one.
    pub id: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Preview {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Preview({} × {})", self.width, self.height)
    }
}

static PREVIEWS: AtomicU64 = AtomicU64::new(1);

/// `frame` upright, with square pixels and small.
pub(crate) fn preview(frame: &VideoFrame, video: &VideoTrack, colour: Colour) -> Result<Preview> {
    let (across, down) = video.pixel_aspect.or(frame.sar).filter(|(w, h)| *w > 0 && *h > 0).unwrap_or((1, 1));
    let wide = (f64::from(frame.width()) * f64::from(across) / f64::from(down)).round() as u32;
    let natural = if video.turns % 2 == 1 { (frame.height(), wide) } else { (wide, frame.height()) };
    let (width, height) = fitted(natural, Some(PREVIEW_SIZE));
    let planes = prepare(frame, video.turns, colour, Target { width, height, chroma_y: 0, bits: 8 })?;
    Ok(Preview { id: PREVIEWS.fetch_add(1, Ordering::Relaxed), width, height, rgba: rgba(&planes, colour.matrix) })
}

/// The size a picture gets: inside `max`, never larger than the source, both sides even.
pub(crate) fn fitted(size: (u32, u32), max: Option<(u32, u32)>) -> (u32, u32) {
    let (w, h) = (f64::from(size.0.max(1)), f64::from(size.1.max(1)));
    let scale = max.map_or(1.0, |(mw, mh)| (f64::from(mw) / w).min(f64::from(mh) / h).min(1.0));
    let even = |v: f64| (((v * scale / 2.0 + 0.01).floor() as u32) * 2).max(2);
    (even(w), even(h))
}

/// Turns and converts one frame. `colour` is the video's resolved colour, whose matrix RGB frames get.
pub(crate) fn prepare(frame: &VideoFrame, turns: u8, colour: Colour, to: Target) -> Result<Planes> {
    let bits = frame.bit_depth();
    if !(8..=16).contains(&bits) || frame.planes().iter().any(|p| p.bit_depth() != bits) {
        return Err(Error::Unsupported(format!("a picture with {bits} bits per sample")));
    }
    let mut rasters: Vec<Raster> = frame.planes().iter().map(raster).collect();
    if frame.family() == ColorFamily::Rgb {
        rasters = rgb_to_ycbcr(&rasters, bits, colour.matrix);
    }
    let rasters: Vec<Raster> = rasters.into_iter().map(|r| turned(r, turns)).collect();
    let sub = frame.subsampling();
    let (from_x, from_y) = if turns % 2 == 1 { (sub.y, sub.x) } else { (sub.x, sub.y) };
    let Some(luma) = rasters.first() else { return Err(Error::Damaged("an empty picture".into())) };
    let ratio = (luma.width as f64 / f64::from(to.width), luma.height as f64 / f64::from(to.height));

    let full = frame.color.full_range || frame.family() == ColorFamily::Rgb;
    let (in_max, out_unit) = (((1u32 << bits) - 1) as f32, f32::from(1u16 << (to.bits - 8)));
    let max = ((1u32 << to.bits) - 1) as f32;
    let depth = Levels { gain: out_unit / f32::from(1u16 << (bits - 8)), offset: 0.0, max };
    let (luma_levels, chroma_levels) = if full {
        let gain = 224.0 * out_unit / in_max;
        (
            Levels { gain: 219.0 * out_unit / in_max, offset: 16.0 * out_unit, max },
            Levels { gain, offset: 128.0 * out_unit - f32::from(1u16 << (bits - 1)) * gain, max },
        )
    } else {
        (depth, depth)
    };

    let (cw, ch) = (to.width.div_ceil(2) as usize, to.height.div_ceil(1 << to.chroma_y) as usize);
    let y_plane = resample(
        luma,
        &Axis::new(luma.width, 0, to.width as usize, 0, ratio.0, false),
        &Axis::new(luma.height, 0, to.height as usize, 0, ratio.1, false),
        luma_levels,
    );
    let chroma = |i: usize| match rasters.get(i) {
        Some(c) => resample(
            c,
            &Axis::new(c.width, from_x, cw, 1, ratio.0, true),
            &Axis::new(c.height, from_y, ch, to.chroma_y, ratio.1, false),
            chroma_levels,
        ),
        None => vec![1u16 << (to.bits - 1); cw * ch],
    };
    Ok(Planes { width: to.width, height: to.height, planes: [y_plane, chroma(1), chroma(2)] })
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft_video::frame::Subsampling;

    fn frame(w: u32, h: u32, sub: Subsampling, luma: impl Fn(u32, u32) -> u8) -> VideoFrame {
        let (cw, ch) = sub.chroma_size(w, h);
        let y = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).map(|(x, y)| luma(x, y)).collect();
        let plane = |w, h, data| Plane::packed(w, h, 8, Samples::U8(data)).unwrap();
        let c = |v| plane(cw, ch, vec![v; (cw * ch) as usize]);
        VideoFrame::new(w, h, ColorFamily::YCbCr, sub, vec![plane(w, h, y), c(90), c(200)], None).unwrap()
    }

    const TARGET: Target = Target { width: 8, height: 4, chroma_y: 1, bits: 8 };

    #[test]
    fn a_matching_frame_passes_through_untouched() {
        let f = frame(8, 4, Subsampling::S420, |x, y| (x * 10 + y) as u8);
        let out = prepare(&f, 0, Colour::assumed(4), TARGET).unwrap();
        assert_eq!(out.planes[0], raster(&f.planes()[0]).data);
        assert_eq!(out.planes[1], vec![90; 8]);
    }

    #[test]
    fn a_quarter_turn_puts_the_top_row_on_the_right() {
        let f = frame(4, 8, Subsampling::S422, |_, y| if y == 0 { 200 } else { 50 });
        let out = prepare(&f, 1, Colour::assumed(4), TARGET).unwrap();
        for row in out.planes[0].chunks(8) {
            assert_eq!(row, [50, 50, 50, 50, 50, 50, 50, 200]);
        }
        assert_eq!(out.planes[2], vec![200; 8]);
        let back = prepare(&f, 3, Colour::assumed(4), TARGET).unwrap();
        assert_eq!(back.planes[0][0], 200);
    }

    #[test]
    fn flat_pictures_stay_flat_through_scaling_and_depth() {
        let f = frame(50, 30, Subsampling::S444, |_, _| 100);
        let out = prepare(&f, 0, Colour::assumed(4), Target { width: 16, height: 8, chroma_y: 0, bits: 10 }).unwrap();
        assert!(out.planes[0].iter().all(|v| *v == 400));
        assert!(out.planes[1].iter().all(|v| *v == 360));
        assert_eq!(out.planes[1].len(), 8 * 8);
    }

    #[test]
    fn full_range_white_and_black_land_on_the_limited_range() {
        let mut f = frame(8, 4, Subsampling::S420, |x, _| if x < 4 { 0 } else { 255 });
        f.color.full_range = true;
        let out = prepare(&f, 0, Colour::assumed(4), TARGET).unwrap();
        assert_eq!((out.planes[0][0], out.planes[0][7]), (16, 235));
    }

    #[test]
    fn sizes_fit_without_enlarging() {
        assert_eq!(fitted((1920, 1080), Some((1280, 1280))), (1280, 720));
        assert_eq!(fitted((640, 360), Some((1920, 1080))), (640, 360));
        assert_eq!(fitted((1081, 1921), None), (1080, 1920));
        assert_eq!(fitted((1080, 1920), Some((1920, 1080))), (606, 1080));
    }
}
