//! Pixel masks for projection shapes, and picking objects out of a scanned scene.
//!
//! A mask covers the shape it belongs to, so it moves and warps with that shape. Picking works
//! on the scan in projector pixels, then the result is carried over to the shape.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::homography::{Point2D, apply_homography, compute_homography, mul_3x3};
use crate::scan::{ProjectorView, SceneScan};
use crate::state::{AppState, ProjectionSurface};

pub const MASK_WIDTH: usize = 1920;
pub const MASK_HEIGHT: usize = 1080;
const MASK_LEN: usize = MASK_WIDTH * MASK_HEIGHT;

const UNIT_QUAD: [Point2D; 4] = [
    Point2D { x: 0.0, y: 0.0 },
    Point2D { x: 1.0, y: 0.0 },
    Point2D { x: 1.0, y: 1.0 },
    Point2D { x: 0.0, y: 1.0 },
];

/// Which pixels of a shape are lit: 255 on, 0 off. Cheap to clone.
#[derive(Clone, PartialEq, Eq)]
pub struct PixelMask(Arc<[u8]>);

impl std::fmt::Debug for PixelMask {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PixelMask({:.1}% lit)", self.coverage() * 100.0)
    }
}

/// How a selection changes a mask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaskOp {
    #[default]
    Add,
    Remove,
    /// Keep only what is both in the mask and in the selection.
    Keep,
}

impl PixelMask {
    pub fn empty() -> Self {
        Self(vec![0; MASK_LEN].into())
    }

    /// `lit` tells for each point of the shape, from 0 to 1 in both directions, if it is on.
    pub fn from_fn(mut lit: impl FnMut(Point2D) -> bool) -> Self {
        let mut pixels = vec![0; MASK_LEN];
        for (i, px) in pixels.iter_mut().enumerate() {
            let at = Point2D::new(
                ((i % MASK_WIDTH) as f64 + 0.5) / MASK_WIDTH as f64,
                ((i / MASK_WIDTH) as f64 + 0.5) / MASK_HEIGHT as f64,
            );
            *px = if lit(at) { 255 } else { 0 };
        }
        Self(pixels.into())
    }

    pub fn pixels(&self) -> &[u8] {
        &self.0
    }

    /// Whether the point of the shape, from 0 to 1 in both directions, is on.
    pub fn is_lit(&self, at: Point2D) -> bool {
        let cell = |value: f64, count: usize| {
            let cell = (value * count as f64).floor();
            (cell >= 0.0 && cell < count as f64).then_some(cell as usize)
        };
        let (x, y) = (cell(at.x, MASK_WIDTH), cell(at.y, MASK_HEIGHT));
        x.zip(y)
            .is_some_and(|(x, y)| self.0[y * MASK_WIDTH + x] != 0)
    }

    /// Whether both are the same copy, so nothing has to be compared.
    pub fn is_same_copy(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Whether nothing is lit. Fast enough to ask for every frame.
    pub fn is_empty(&self) -> bool {
        (self.0.chunks(4096)).all(|part| part.iter().fold(0, |any, px| any | px) == 0)
    }

    /// Part of the shape that is lit, from 0 to 1.
    pub fn coverage(&self) -> f64 {
        self.0.iter().filter(|&&p| p != 0).count() as f64 / MASK_LEN as f64
    }

    /// Left, top, right and bottom of what is lit, from 0 to 1.
    pub fn bounds(&self) -> Option<[f64; 4]> {
        let mut b = [usize::MAX, usize::MAX, 0, 0];
        for (i, _) in self.0.iter().enumerate().filter(|(_, p)| **p != 0) {
            let (x, y) = (i % MASK_WIDTH, i / MASK_WIDTH);
            b = [b[0].min(x), b[1].min(y), b[2].max(x + 1), b[3].max(y + 1)];
        }
        (b[2] > 0).then(|| {
            let (w, h) = (MASK_WIDTH as f64, MASK_HEIGHT as f64);
            [
                b[0] as f64 / w,
                b[1] as f64 / h,
                b[2] as f64 / w,
                b[3] as f64 / h,
            ]
        })
    }

    /// Applies `selection` to `mask`. A shape without a mask is fully lit, but adding to it
    /// starts from nothing: otherwise the first pick would change nothing.
    pub fn combine(mask: Option<&Self>, op: MaskOp, selection: &Self) -> Self {
        let Some(mask) = mask else {
            return match op {
                MaskOp::Add | MaskOp::Keep => selection.clone(),
                MaskOp::Remove => selection.inverted(),
            };
        };
        let pixels: Vec<u8> = mask
            .0
            .iter()
            .zip(selection.0.iter())
            .map(|(&m, &s)| match op {
                MaskOp::Add => m | s,
                MaskOp::Remove => m & !s,
                MaskOp::Keep => m & s,
            })
            .collect();
        Self(pixels.into())
    }

    pub fn inverted(&self) -> Self {
        let pixels: Vec<u8> = self.0.iter().map(|p| !p).collect();
        Self(pixels.into())
    }

    /// Paints a round brush along `path`. `radius` is a part of the width of the shape.
    pub fn paint(&mut self, path: &[Point2D], radius: f64, lit: bool) {
        let to_pixel = |p: Point2D| (p.x * MASK_WIDTH as f64, p.y * MASK_HEIGHT as f64);
        let r = (radius * MASK_WIDTH as f64).max(0.75);
        let value = if lit { 255 } else { 0 };
        let pixels = Arc::make_mut(&mut self.0);
        for i in 0..path.len() {
            let (ax, ay) = to_pixel(path[i.saturating_sub(1)]);
            let (bx, by) = to_pixel(path[i]);
            let rows = clamp_range(ay.min(by) - r, ay.max(by) + r, MASK_HEIGHT);
            for y in rows {
                for x in clamp_range(ax.min(bx) - r, ax.max(bx) + r, MASK_WIDTH) {
                    let (px, py) = (x as f64 + 0.5 - ax, y as f64 + 0.5 - ay);
                    let (dx, dy) = (bx - ax, by - ay);
                    let t = ((px * dx + py * dy) / (dx * dx + dy * dy).max(1e-9)).clamp(0.0, 1.0);
                    if (px - dx * t).hypot(py - dy * t) <= r {
                        pixels[y * MASK_WIDTH + x] = value;
                    }
                }
            }
        }
    }
}

fn clamp_range(from: f64, to: f64, len: usize) -> std::ops::Range<usize> {
    let clamp = |v: f64| v.clamp(0.0, len as f64) as usize;
    clamp(from.floor())..clamp(to.ceil() + 1.0)
}

/// Saved as the lengths of runs of equal pixels, starting with an unlit one. Each length is
/// written 5 bits at a time, smallest first, as characters from `RUN_CHARS`. The upper half of
/// those means that more bits follow.
const RUN_CHARS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

fn encode_runs(pixels: &[u8]) -> String {
    let mut out = String::new();
    let mut write = |mut len: usize| {
        while len >= 32 {
            out.push(RUN_CHARS[32 + (len & 31)] as char);
            len >>= 5;
        }
        out.push(RUN_CHARS[len] as char);
    };
    let (mut current, mut len) = (0, 0);
    for &px in pixels {
        if px != current {
            write(len);
            (current, len) = (px, 0);
        }
        len += 1;
    }
    write(len);
    out
}

fn decode_runs(text: &str) -> Option<Vec<u8>> {
    let mut pixels = Vec::with_capacity(MASK_LEN);
    let (mut value, mut len, mut shift) = (0u8, 0usize, 0u32);
    for c in text.bytes() {
        let digit = RUN_CHARS.iter().position(|&r| r == c)?;
        len |= (digit & 31).checked_shl(shift)?;
        shift += 5;
        if len > MASK_LEN - pixels.len() || shift > 30 {
            return None;
        }
        if digit < 32 {
            pixels.resize(pixels.len() + len, value);
            (value, len, shift) = (!value, 0, 0);
        }
    }
    (pixels.len() == MASK_LEN).then_some(pixels)
}

impl Serialize for PixelMask {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&encode_runs(&self.0))
    }
}

/// Reads a saved mask. One that cannot be read must not keep the rest of the project from
/// loading, so it becomes an empty mask.
pub(crate) fn deserialize_mask<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<PixelMask>, D::Error> {
    let saved = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(saved.map(|value| {
        value
            .as_str()
            .and_then(decode_runs)
            .map_or_else(PixelMask::empty, |pixels| PixelMask(pixels.into()))
    }))
}

/// Maps points of the stage to points of the projector picture, both from 0 to 1.
pub fn stage_to_projector(state: &AppState, projector_size: [u32; 2]) -> [[f64; 3]; 3] {
    compute_homography(UNIT_QUAD, state.corners_on_output(projector_size))
}

/// What the user pointed at in a scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PickKind {
    /// The whole object: grows from the point until color or depth changes.
    #[default]
    Object,
    /// Everything with the color found at the point, anywhere in the scene.
    Color,
}

/// Picks out of `scene` at `at`, a point of `surface`, and returns it as a mask for that
/// surface. `reach`, from 0 to 1, is how different things may be and still be picked. `None` if
/// the point is outside the scan.
pub fn pick_for_surface(
    state: &AppState,
    surface: &ProjectionSurface,
    scene: &SceneScan,
    at: Point2D,
    kind: PickKind,
    reach: f64,
) -> Option<PixelMask> {
    let (w, h) = (scene.picture.width as usize, scene.picture.height as usize);
    let to_scan = mul_3x3(
        stage_to_projector(state, [scene.picture.width, scene.picture.height]),
        compute_homography(UNIT_QUAD, surface.points),
    );
    let scan_pixel = |p: Point2D| {
        let q = apply_homography(to_scan, p.x, p.y);
        let inside = (0.0..1.0).contains(&q.x) && (0.0..1.0).contains(&q.y);
        inside.then(|| (q.y * h as f64) as usize * w + (q.x * w as f64) as usize)
    };
    let seed = scan_pixel(at)?;
    let patches = scene.patches();
    let picked = match kind {
        PickKind::Object => patches.pick_object(seed, reach as f32),
        PickKind::Color => patches.pick_color(seed, reach as f32),
    };
    Some(PixelMask::from_fn(|p| {
        scan_pixel(p).is_some_and(|i| picked[i])
    }))
}

/// Side of a patch in scan pixels, before it is fitted to the edges in the picture.
const PATCH: usize = 9;
const PATCH_ROUNDS: usize = 6;
/// How much shape counts against color when fitting patches. Higher makes rounder patches.
const PATCH_ROUNDNESS: f32 = 9.0;
/// Shadows and folds change lightness much more than color, so it counts less.
const LIGHTNESS_WEIGHT: f32 = 0.45;
/// Depth runs from 0 to 1, colors to about 100.
const DEPTH_WEIGHT: f32 = 150.0;
/// Enclosed gaps up to this part of the picked area are filled: ornaments belong to the tree.
const FILL_GAPS: f32 = 0.04;

/// How much drifting away from the color at the picked point counts against a single jump.
const DRIFT_WEIGHT: f32 = 0.6;

/// Fine steps at the start, where most objects separate.
fn reach_to_distance(reach: f32) -> f32 {
    1.0 + reach.clamp(0.0, 1.0).powi(2) * 40.0
}

type Feature = [f32; 4];

/// The scan cut into small patches that follow its edges. A patch averages fine texture, such
/// as needles, so an object can be grown as a whole and still end exactly at its edge.
#[derive(Debug, PartialEq)]
pub struct Patches {
    width: usize,
    height: usize,
    /// Lightness, two color axes and depth of every pixel.
    pixels: Vec<Feature>,
    labels: Vec<u32>,
    means: Vec<Feature>,
    neighbors: Vec<Vec<u32>>,
}

fn distance(a: &Feature, b: &Feature) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f32>()
}

/// CIE Lab, where equal distances look equally different, with weighted lightness.
fn to_color([r, g, b]: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = [r, g, b].map(|c| (f32::from(c) / 255.0).powf(2.2));
    let f = |v: f32| {
        if v > 0.008_856 {
            v.cbrt()
        } else {
            7.787 * v + 0.137_93
        }
    };
    let x = f((0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.9505);
    let y = f(0.2126 * r + 0.7152 * g + 0.0722 * b);
    let z = f((0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.089);
    [
        (116.0 * y - 16.0) * LIGHTNESS_WEIGHT,
        500.0 * (x - y),
        200.0 * (y - z),
    ]
}

impl Patches {
    pub(crate) fn new(picture: &ProjectorView, depth: Option<&ProjectorView>) -> Self {
        let (w, h) = (picture.width as usize, picture.height as usize);
        let depth_at = |x: usize, y: usize| {
            let d = depth?;
            let (dw, dh) = (d.width as usize, d.height as usize);
            let i = ((y * dh / h) * dw + x * dw / w) * 4;
            (d.rgba8[i + 3] != 0).then(|| f32::from(d.rgba8[i]) / 255.0 * DEPTH_WEIGHT)
        };
        let mut pixels = Vec::with_capacity(w * h);
        for (i, px) in picture.rgba8.as_chunks::<4>().0.iter().enumerate() {
            let [l, a, b] = to_color([px[0], px[1], px[2]]);
            let x = i % w;
            // Unknown depth carries on from the left, so it does not look like an edge.
            let before = if x > 0 { pixels[i - 1] } else { [0.0; 4] };
            pixels.push([l, a, b, depth_at(x, i / w).unwrap_or(before[3])]);
        }

        let (cols, rows) = ((w / PATCH).max(1), (h / PATCH).max(1));
        let mut labels = vec![0u32; w * h];
        for (i, label) in labels.iter_mut().enumerate() {
            let (col, row) = ((i % w * cols) / w, (i / w * rows) / h);
            *label = (row * cols + col) as u32;
        }
        let mut means = vec![[0.0; 4]; cols * rows];
        let mut centers = vec![[0.0f32; 2]; cols * rows];
        let roundness = (PATCH_ROUNDNESS / PATCH as f32).powi(2);
        for round in 0..=PATCH_ROUNDS {
            let mut sums = vec![([0.0f32; 4], [0.0f32; 2], 0.0f32); cols * rows];
            for (i, &label) in labels.iter().enumerate() {
                let (feature, center, count) = &mut sums[label as usize];
                for (s, v) in feature.iter_mut().zip(pixels[i]) {
                    *s += v;
                }
                center[0] += (i % w) as f32;
                center[1] += (i / w) as f32;
                *count += 1.0;
            }
            for (k, (feature, center, count)) in sums.into_iter().enumerate() {
                if count > 0.0 {
                    means[k] = feature.map(|v| v / count);
                    centers[k] = center.map(|v| v / count);
                }
            }
            if round == PATCH_ROUNDS {
                break;
            }
            for (i, label) in labels.iter_mut().enumerate() {
                let (x, y) = (i % w, i / w);
                let (col, row) = (x * cols / w, y * rows / h);
                let mut best = f32::MAX;
                for r in row.saturating_sub(1)..(row + 2).min(rows) {
                    for c in col.saturating_sub(1)..(col + 2).min(cols) {
                        let k = r * cols + c;
                        let [cx, cy] = centers[k];
                        let apart = (x as f32 - cx).powi(2) + (y as f32 - cy).powi(2);
                        let d = distance(&pixels[i], &means[k]) + apart * roundness;
                        if d < best {
                            best = d;
                            *label = k as u32;
                        }
                    }
                }
            }
        }

        let mut neighbors = vec![Vec::new(); cols * rows];
        let mut touch = |a: u32, b: u32| {
            if a != b {
                neighbors[a as usize].push(b);
                neighbors[b as usize].push(a);
            }
        };
        for i in 0..w * h {
            if i % w + 1 < w {
                touch(labels[i], labels[i + 1]);
            }
            if i + w < w * h {
                touch(labels[i], labels[i + w]);
            }
        }
        for list in &mut neighbors {
            list.sort_unstable();
            list.dedup();
        }
        Self {
            width: w,
            height: h,
            pixels,
            labels,
            means,
            neighbors,
        }
    }

    /// Grows from `seed` over neighboring patches. The way to a patch is as hard as its hardest
    /// step: a jump in color or depth, or drifting far from where it started.
    fn pick_object(&self, seed: usize, reach: f32) -> Vec<bool> {
        let start = self.labels[seed];
        let near = &self.neighbors[start as usize];
        let mut home = self.means[start as usize];
        let mut count = 1.0;
        for &n in near {
            let mean = &self.means[n as usize];
            if distance(mean, &self.means[start as usize]).sqrt() < 12.0 {
                home.iter_mut().zip(mean).for_each(|(h, m)| *h += m);
                count += 1.0;
            }
        }
        let home = home.map(|v| v / count);

        let limit = reach_to_distance(reach) * 100.0;
        let mut picked = vec![false; self.means.len()];
        let mut queue = BinaryHeap::from([(Reverse(0u32), start)]);
        while let Some((Reverse(cost), patch)) = queue.pop() {
            if std::mem::replace(&mut picked[patch as usize], true) {
                continue;
            }
            for &next in &self.neighbors[patch as usize] {
                let mean = &self.means[next as usize];
                let step = distance(mean, &self.means[patch as usize]).sqrt();
                // Depth slopes across a room, so only its jumps tell objects apart.
                let drift =
                    distance(&[mean[0], mean[1], mean[2], home[3]], &home).sqrt() * DRIFT_WEIGHT;
                let next_cost = cost.max((step.max(drift) * 100.0) as u32);
                if next_cost as f32 <= limit && !picked[next as usize] {
                    queue.push((Reverse(next_cost), next));
                }
            }
        }
        let mut lit: Vec<bool> = self.labels.iter().map(|&l| picked[l as usize]).collect();
        self.fill_gaps(&mut lit);
        lit
    }

    fn pick_color(&self, seed: usize, reach: f32) -> Vec<bool> {
        let (x, y) = (seed % self.width, seed / self.width);
        let mut color = [0.0f32; 3];
        let mut count = 0.0;
        for y in y.saturating_sub(1)..(y + 2).min(self.height) {
            for x in x.saturating_sub(1)..(x + 2).min(self.width) {
                let px = &self.pixels[y * self.width + x];
                color.iter_mut().zip(px).for_each(|(c, p)| *c += p);
                count += 1.0;
            }
        }
        let [l, a, b] = color.map(|v| v / count);
        let limit = reach_to_distance(reach);
        self.pixels
            .iter()
            .map(|p| distance(&[p[0], p[1], p[2], 0.0], &[l, a, b, 0.0]).sqrt() <= limit)
            .collect()
    }

    fn fill_gaps(&self, lit: &mut [bool]) {
        let area = lit.iter().filter(|&&l| l).count();
        let largest = (area as f32 * FILL_GAPS) as usize;
        let mut seen = lit.to_vec();
        let mut gap = Vec::new();
        for start in 0..lit.len() {
            if seen[start] {
                continue;
            }
            seen[start] = true;
            gap.clear();
            gap.push(start);
            let mut open = false;
            let mut next = 0;
            while next < gap.len() {
                let i = gap[next];
                next += 1;
                let (x, y) = (i % self.width, i / self.width);
                open |= x == 0 || y == 0 || x + 1 == self.width || y + 1 == self.height;
                let mut visit = |inside: bool, j: usize| {
                    if inside && !std::mem::replace(&mut seen[j], true) {
                        gap.push(j);
                    }
                };
                visit(x > 0, i.wrapping_sub(1));
                visit(x + 1 < self.width, i + 1);
                visit(y > 0, i.wrapping_sub(self.width));
                visit(y + 1 < self.height, i + self.width);
            }
            if !open && gap.len() <= largest {
                for &i in &gap {
                    lit[i] = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mask_is_saved_with_its_shape() {
        let mut mask = PixelMask::empty();
        mask.paint(
            &[Point2D::new(0.2, 0.2), Point2D::new(0.7, 0.6)],
            0.03,
            true,
        );
        mask.paint(&[Point2D::new(0.0, 0.0)], 0.01, true);
        let surface = ProjectionSurface {
            mask: Some(mask),
            ..ProjectionSurface::default()
        };
        let json = serde_json::to_string(&surface).unwrap();
        assert!(json.len() < 20_000, "{} bytes", json.len());
        let loaded: ProjectionSurface = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, surface);

        let plain = serde_json::to_string(&ProjectionSurface::default()).unwrap();
        assert!(!plain.contains("\"mask\""));
        let broken = r#"{"mask": "__________"}"#;
        let loaded: ProjectionSurface = serde_json::from_str(broken).unwrap();
        assert_eq!(loaded.mask, Some(PixelMask::empty()));
    }

    #[test]
    fn combines_masks() {
        let left = PixelMask::from_fn(|p| p.x < 0.5);
        let top = PixelMask::from_fn(|p| p.y < 0.5);
        let part = |mask: Option<&PixelMask>, op| PixelMask::combine(mask, op, &top).coverage();
        assert_eq!(part(Some(&left), MaskOp::Add), 0.75);
        assert_eq!(part(Some(&left), MaskOp::Remove), 0.25);
        assert_eq!(part(Some(&left), MaskOp::Keep), 0.25);
        assert_eq!(part(None, MaskOp::Add), 0.5);
        assert_eq!(part(None, MaskOp::Remove), 0.5);
        assert_eq!(left.bounds(), Some([0.0, 0.0, 0.5, 1.0]));
    }

    #[test]
    fn a_pick_follows_the_alignment() {
        // A white square in the middle of the projector picture.
        let (width, height) = (320u32, 180u32);
        let rgba8 = (0..width * height)
            .flat_map(|i| {
                let (x, y) = (i % width, i / width);
                let lit = (120..200).contains(&x) && (50..130).contains(&y);
                [if lit { 230 } else { 40 }, 40, 40, 255]
            })
            .collect();
        let picture = ProjectorView {
            width,
            height,
            rgba8,
        };
        let scene = SceneScan::new(picture, None, None);
        // The stage only fills the right half of the projector.
        let mut state = AppState::default();
        state.projection.corners = Some([
            Point2D::new(0.5, 0.0),
            Point2D::new(1.0, 0.0),
            Point2D::new(1.0, 1.0),
            Point2D::new(0.5, 1.0),
        ]);
        let surface = ProjectionSurface::default();
        let at = Point2D::new(0.1, 0.5);
        let mask =
            pick_for_surface(&state, &surface, &scene, at, PickKind::Object, 0.4).expect("pick");
        let [left, top, right, bottom] = mask.bounds().unwrap();
        assert_eq!(left, 0.0);
        assert!((right - 0.25).abs() < 0.01, "{right}");
        assert!((top - 50.0 / 180.0).abs() < 0.01, "{top}");
        assert!((bottom - 130.0 / 180.0).abs() < 0.01, "{bottom}");
    }
}
