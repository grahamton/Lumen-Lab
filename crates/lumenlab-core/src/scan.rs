//! Structured-light scene scan maths: which stripe images to project, how to read them back
//! from camera images, and how to rebuild the scene as seen from the projector.
//!
//! The approach (Gray code stripes, each followed by its inverse) follows MapMap's
//! `src/automap` by Alexandre Quessy (GPL-3.0-or-later, https://github.com/mapmapteam/mapmap).

use std::sync::OnceLock;

use crate::mask::Patches;

/// Widest grid the scan resolves. Larger outputs use cells of 2, 4... output pixels, because
/// a webcam cannot separate single-pixel stripes on a 4K projector.
const MAX_CELLS_WIDE: u32 = 1920;
/// White minus black, in gray levels, below which the projector does not light a camera pixel.
const MIN_LIT_CONTRAST: i32 = 12;
/// Stripes this many bits or more above the finest are wide enough to be read reliably, so an
/// ambiguous reading there means a reflection or a shadow edge.
const COARSE_BIT: u32 = 3;
/// Gray level under which a longer exposure shows more texture.
const TOO_DARK: u8 = 80;
const HOLE_FILL_PASSES: usize = 3;
const HOLE_FILL_MIN_NEIGHBOURS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanAxis {
    Columns,
    Rows,
}

/// One projected image of the scan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanStep {
    White,
    Black,
    Stripes {
        axis: ScanAxis,
        bit: u32,
        inverted: bool,
    },
}

/// The full sequence of images for one output size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScanPlan {
    /// Each cell is `1 << cell_shift` output pixels wide and high.
    pub cell_shift: u32,
    /// Size of the scan grid in cells.
    pub cells: [u32; 2],
}

impl ScanPlan {
    pub fn new(output_size: [u32; 2]) -> Self {
        let [w, h] = output_size.map(|v| v.max(1));
        let mut cell_shift = 0;
        while w.div_ceil(1 << cell_shift) > MAX_CELLS_WIDE {
            cell_shift += 1;
        }
        Self {
            cell_shift,
            cells: [w.div_ceil(1 << cell_shift), h.div_ceil(1 << cell_shift)],
        }
    }

    /// White, black, then each stripe image followed by its inverse, widest stripes first.
    pub fn steps(&self) -> Vec<ScanStep> {
        let mut steps = vec![ScanStep::White, ScanStep::Black];
        for (axis, length) in [
            (ScanAxis::Columns, self.cells[0]),
            (ScanAxis::Rows, self.cells[1]),
        ] {
            for bit in (0..bits_for(length)).rev() {
                for inverted in [false, true] {
                    steps.push(ScanStep::Stripes {
                        axis,
                        bit,
                        inverted,
                    });
                }
            }
        }
        steps
    }

    /// Whether `step` lights output pixel `(x, y)`. The GPU shader implements the same rule.
    pub fn is_lit(&self, step: ScanStep, x: u32, y: u32) -> bool {
        match step {
            ScanStep::White => true,
            ScanStep::Black => false,
            ScanStep::Stripes {
                axis,
                bit,
                inverted,
            } => {
                let pixel = match axis {
                    ScanAxis::Columns => x,
                    ScanAxis::Rows => y,
                };
                ((to_gray(pixel >> self.cell_shift) >> bit) & 1 == 1) != inverted
            }
        }
    }
}

fn bits_for(length: u32) -> u32 {
    (u32::BITS - length.saturating_sub(1).leading_zeros()).max(1)
}

fn to_gray(value: u32) -> u32 {
    value ^ (value >> 1)
}

fn from_gray(mut gray: u32) -> u32 {
    let mut shift = 16;
    while shift > 0 {
        gray ^= gray >> shift;
        shift /= 2;
    }
    gray
}

/// The scene as the projector sees it. Pixels nobody could read are transparent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectorView {
    pub width: u32,
    pub height: u32,
    pub rgba8: Vec<u8>,
}

impl ProjectorView {
    /// Replaces what is too dark to read with `long`, the same scene filmed with an exposure
    /// `stops` longer, dimmed to match.
    pub fn fill_dark_from(&mut self, long: &Self, stops: i32) {
        // Camera pixel values follow light to the power of about 1 / 2.2.
        let gain = 0.5f32.powf(stops as f32 / 2.2);
        for (px, long) in self
            .rgba8
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(long.rgba8.as_chunks::<4>().0)
        {
            let brightest = px[0].max(px[1]).max(px[2]);
            if long[3] != 0 && (px[3] == 0 || brightest < TOO_DARK) {
                let dimmed = |c: u8| (f32::from(c) * gain) as u8;
                *px = [dimmed(long[0]), dimmed(long[1]), dimmed(long[2]), 255];
            }
        }
    }
}

/// What a scan found, seen from the projector.
pub struct SceneScan {
    pub picture: ProjectorView,
    /// The same with a longer exposure: bright surfaces are blown out, dark ones show texture.
    pub dark_detail: Option<ProjectorView>,
    /// `None` if the camera sits too close to the projector, or the scene is flat.
    pub depth: Option<ProjectorView>,
    patches: OnceLock<Patches>,
}

impl SceneScan {
    pub fn new(
        picture: ProjectorView,
        dark_detail: Option<ProjectorView>,
        depth: Option<ProjectorView>,
    ) -> Self {
        Self {
            picture,
            dark_detail,
            depth,
            patches: OnceLock::new(),
        }
    }

    /// The scan prepared for picking objects. The first call takes about a second.
    pub fn patches(&self) -> &Patches {
        self.patches
            .get_or_init(|| Patches::new(&self.picture, self.depth.as_ref()))
    }
}

/// Reads the camera images of a scan one at a time, in the order of [`ScanPlan::steps`].
pub struct ScanDecoder {
    plan: ScanPlan,
    white: Vec<u8>,
    contrast: Vec<u8>,
    /// First image of the stripe pair being read.
    stripes: Vec<u8>,
    codes: [Vec<u16>; 2],
}

impl ScanDecoder {
    pub fn new(plan: ScanPlan) -> Self {
        Self {
            plan,
            white: Vec::new(),
            contrast: Vec::new(),
            stripes: Vec::new(),
            codes: [Vec::new(), Vec::new()],
        }
    }

    /// Reads the gray levels filmed while `step` was projected.
    pub fn add(&mut self, step: ScanStep, luma: &[u8]) {
        match step {
            ScanStep::White => self.white = luma.to_vec(),
            ScanStep::Black => {
                self.contrast = self
                    .white
                    .iter()
                    .zip(luma)
                    .map(|(&w, &b)| {
                        let contrast = w.saturating_sub(b);
                        if i32::from(contrast) >= MIN_LIT_CONTRAST {
                            contrast
                        } else {
                            0
                        }
                    })
                    .collect();
                self.codes = [vec![0; luma.len()], vec![0; luma.len()]];
            }
            ScanStep::Stripes {
                inverted: false, ..
            } => self.stripes = luma.to_vec(),
            ScanStep::Stripes { axis, bit, .. } => {
                let codes = &mut self.codes[axis as usize];
                for (((code, contrast), &stripe), &inverse) in codes
                    .iter_mut()
                    .zip(&mut self.contrast)
                    .zip(&self.stripes)
                    .zip(luma)
                {
                    let difference = i32::from(stripe) - i32::from(inverse);
                    if bit >= COARSE_BIT && difference.abs() * 10 < i32::from(*contrast) {
                        *contrast = 0;
                    }
                    if difference > 0 {
                        *code |= 1 << bit;
                    }
                }
            }
        }
    }

    /// Share of the camera image lit by the projector, once white and black were read.
    pub fn lit_share(&self) -> f32 {
        let lit = self.contrast.iter().filter(|&&c| c > 0).count();
        lit as f32 / self.contrast.len().max(1) as f32
    }

    /// Mean camera position that saw each cell, for a camera image `width` pixels wide. Cells
    /// seen in places far apart were misread somewhere and are left out.
    pub fn camera_points(&self, width: u32) -> Vec<Option<[f32; 2]>> {
        let max_spread = (width / 100).max(4);
        // Sum of x, sum of y, count, then the bounds of x and y.
        let empty = ([0u32; 3], [u32::MAX, 0, u32::MAX, 0]);
        let mut seen = vec![empty; (self.plan.cells[0] * self.plan.cells[1]) as usize];
        for i in 0..self.contrast.len() {
            if let Some(cell) = self.cell_at(i) {
                let (x, y) = (i as u32 % width, i as u32 / width);
                let (sum, [x0, x1, y0, y1]) = &mut seen[cell];
                *sum = [sum[0] + x, sum[1] + y, sum[2] + 1];
                (*x0, *x1) = ((*x0).min(x), (*x1).max(x));
                (*y0, *y1) = ((*y0).min(y), (*y1).max(y));
            }
        }
        seen.into_iter()
            .map(|([x, y, n], [x0, x1, y0, y1])| {
                (n > 0 && x1 - x0 <= max_spread && y1 - y0 <= max_spread)
                    .then_some([x as f32 / n as f32, y as f32 / n as f32])
            })
            .collect()
    }

    /// Index of the grid cell that lit camera pixel `i`.
    fn cell_at(&self, i: usize) -> Option<usize> {
        if self.contrast.get(i).is_none_or(|&c| c == 0) {
            return None;
        }
        let [w, h] = self.plan.cells;
        let x = from_gray(u32::from(self.codes[0][i]));
        let y = from_gray(u32::from(self.codes[1][i]));
        (x < w && y < h).then_some((y * w + x) as usize)
    }

    /// Moves the camera picture (`rgb8`, filmed under white light) into the projector's view.
    pub fn projector_view(&self, rgb8: &[u8]) -> ProjectorView {
        let [w, h] = self.plan.cells;
        let mut sums = vec![[0u32; 4]; (w * h) as usize];
        for (i, rgb) in rgb8.as_chunks::<3>().0.iter().enumerate() {
            let Some(cell) = self.cell_at(i) else {
                continue;
            };
            let sum = &mut sums[cell];
            for c in 0..3 {
                sum[c] += u32::from(rgb[c]);
            }
            sum[3] += 1;
        }

        let mut rgba8 = Vec::with_capacity(sums.len() * 4);
        for [r, g, b, n] in sums {
            let mean = |sum: u32| sum.checked_div(n).unwrap_or(0) as u8;
            let alpha = if n == 0 { 0 } else { 255 };
            rgba8.extend_from_slice(&[mean(r), mean(g), mean(b), alpha]);
        }
        for _ in 0..HOLE_FILL_PASSES {
            fill_holes(&mut rgba8, w as usize, h as usize);
        }
        ProjectorView {
            width: w,
            height: h,
            rgba8,
        }
    }
}

/// Gives each empty pixel the average of its filled neighbours.
pub(crate) fn fill_holes(rgba8: &mut [u8], w: usize, h: usize) {
    let before = rgba8.to_vec();
    for y in 0..h {
        for x in 0..w {
            let at = (y * w + x) * 4;
            if before[at + 3] != 0 {
                continue;
            }
            let mut sum = [0u32; 3];
            let mut count = 0;
            for ny in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let n = (ny * w + nx) * 4;
                    if before[n + 3] != 0 {
                        for c in 0..3 {
                            sum[c] += u32::from(before[n + c]);
                        }
                        count += 1;
                    }
                }
            }
            if count >= HOLE_FILL_MIN_NEIGHBOURS {
                for c in 0..3 {
                    rgba8[at + c] = (sum[c] / count) as u8;
                }
                rgba8[at + 3] = 255;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gray_code_round_trips_and_neighbours_differ_by_one_bit() {
        for value in 0..4096 {
            assert_eq!(from_gray(to_gray(value)), value);
            assert_eq!((to_gray(value) ^ to_gray(value + 1)).count_ones(), 1);
        }
    }

    #[test]
    fn plan_uses_larger_cells_on_a_4k_output() {
        let hd = ScanPlan::new([1920, 1080]);
        assert_eq!((hd.cell_shift, hd.cells), (0, [1920, 1080]));
        assert_eq!(hd.steps().len(), 2 + 2 * (11 + 11));
        let uhd = ScanPlan::new([3840, 2160]);
        assert_eq!((uhd.cell_shift, uhd.cells), (1, [1920, 1080]));
    }

    /// Films a tilted, noisy, textured scene and checks each colour lands where the projector
    /// would have to aim to hit it.
    #[test]
    fn simulated_scan_recovers_the_projector_view() {
        let (cam_w, cam_h) = (480u32, 360u32);
        let plan = ScanPlan::new([320, 200]);
        // Camera pixel to output pixel: shifted, scaled and skewed, partly off the projection.
        let to_output = |x: u32, y: u32| {
            let (x, y) = (f64::from(x) - 60.0, f64::from(y) - 50.0);
            (x * 0.9 + y * 0.08, y * 0.85 - x * 0.05)
        };
        // Left half of the output hits something red, right half something green.
        let colour = |u: f64| {
            if u < 160.0 {
                [200, 40, 40]
            } else {
                [40, 200, 40]
            }
        };
        let film = |step: ScanStep| -> Vec<u8> {
            (0..cam_h)
                .flat_map(|y| (0..cam_w).map(move |x| (x, y)))
                .flat_map(|(x, y)| {
                    let (u, v) = to_output(x, y);
                    let inside = u >= 0.0 && v >= 0.0 && u < 320.0 && v < 200.0;
                    let noise = ((x * 31 + y * 17) % 5) as u8;
                    let lit = inside && plan.is_lit(step, u as u32, v as u32);
                    colour(u).map(|c| if lit { c + noise } else { 10 + noise })
                })
                .collect()
        };
        let luma = |rgb: &[u8]| -> Vec<u8> {
            rgb.as_chunks::<3>()
                .0
                .iter()
                .map(|p| ((u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])) / 3) as u8)
                .collect()
        };

        let mut decoder = ScanDecoder::new(plan);
        for step in plan.steps() {
            decoder.add(step, &luma(&film(step)));
        }
        assert!(decoder.lit_share() > 0.3 && decoder.lit_share() < 0.7);

        let view = decoder.projector_view(&film(ScanStep::White));
        assert_eq!((view.width, view.height), (320, 200));
        let pixel = |x: u32, y: u32| {
            let at = ((y * view.width + x) * 4) as usize;
            &view.rgba8[at..at + 4]
        };
        for y in [20, 100, 180] {
            for x in [20, 100, 155] {
                assert!(pixel(x, y)[0] > 150 && pixel(x, y)[3] == 255, "{x},{y}");
            }
            for x in [165, 220, 300] {
                assert!(pixel(x, y)[1] > 150 && pixel(x, y)[3] == 255, "{x},{y}");
            }
        }
    }

    #[test]
    fn a_longer_exposure_fills_in_only_what_is_too_dark() {
        let view = |rgba8: &[u8]| ProjectorView {
            width: 3,
            height: 1,
            rgba8: rgba8.to_vec(),
        };
        let mut picture = view(&[200, 180, 90, 255, 20, 30, 10, 255, 0, 0, 0, 0]);
        let long = view(&[255, 255, 200, 255, 40, 60, 20, 255, 100, 50, 0, 255]);
        picture.fill_dark_from(&long, 2);
        assert_eq!(picture.rgba8[..4], [200, 180, 90, 255]);
        assert_eq!(picture.rgba8[4..8], [21, 31, 10, 255]);
        assert_eq!(picture.rgba8[8..], [53, 26, 0, 255]);
    }

    #[test]
    fn unlit_scene_stays_transparent() {
        let plan = ScanPlan::new([64, 64]);
        let mut decoder = ScanDecoder::new(plan);
        for step in plan.steps() {
            decoder.add(step, &[50; 100]);
        }
        assert_eq!(decoder.lit_share(), 0.0);
        let view = decoder.projector_view(&[50; 300]);
        assert!(view.rgba8.iter().all(|&b| b == 0));
    }
}
