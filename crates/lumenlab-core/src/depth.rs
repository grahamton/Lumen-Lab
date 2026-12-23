//! Rough scene depth from a scan, without calibrating the camera or the projector.
//!
//! The biggest flat thing in view becomes the first reference. A flat surface maps
//! from camera to projector by one homography; anything off that surface lands beside where the
//! homography predicts, always along lines through one point (the epipole), and further beside
//! the further it stands out. That shift is the depth used here ("plane plus parallax"), and it
//! holds whatever the camera position or the projector's keystone setting. The bend of the camera's
//! lens is worked out along the way.
//!
//! That leaves two things open: which side of the reference is nearer, and whether it really is the
//! back of the room. Both are settled by the flat surface with next to nothing behind it.

use crate::homography::{Point2D, compute_homography, mul_3x3, solve_linear_system_8x8};
use crate::scan::{ProjectorView, fill_holes};

type Vec3 = [f64; 3];
type Mat3 = [[f64; 3]; 3];

/// Distances below are in scan cells.
const FLAT_TOLERANCE: f64 = 2.0;
/// Shift beyond which a point surely stands off the reference surface, lens distortion included.
const OFF_SURFACE: f64 = 4.0;
/// Further than this from its line, a point was misread.
const LINE_TOLERANCE: f64 = 3.0;
const MIN_POINTS: usize = 500;
/// Share of the view that has to stand off the reference surface.
const MIN_OFF_SURFACE_SHARE: f64 = 0.01;
/// Share of those points that has to agree on the epipole.
const MIN_LINE_SHARE: f64 = 0.5;
/// A flat surface that explains this share of what depth explains wins.
const FLAT_SCORE_SHARE: f64 = 0.95;
/// Shift from the backdrop, in cells, that still belongs to it.
const BACKDROP_TOLERANCE: f64 = 1.5;
/// How much a point behind a backdrop candidate counts against it.
const BEHIND_PENALTY: f64 = 3.0;
/// Of the points in front of the backdrop, the share below the one shown as white. The rest are
/// white too, so one very near thing does not leave everything else dark.
const NEAR_PERCENT: usize = 90;
const SAMPLES: usize = 3000;
const ROUNDS: usize = 600;
/// Output is `1 / STEP` of the scan grid in each direction, each pixel the median of a window.
const STEP: usize = 2;
const WINDOW: usize = 3;
const MIN_WINDOW_POINTS: usize = 5;
const FILL_PASSES: usize = 8;

pub const NO_DEPTH: &str =
    "No depth found. Move the camera further to the side of the projector and scan again";

/// A camera point and the projector point that lit it, both centred and in units of one width.
#[derive(Clone, Copy)]
struct Match {
    camera: Vec3,
    projector: Vec3,
}

/// Builds a gray picture of the scene from the projector's view: black is the furthest, white
/// the nearest, transparent unknown.
///
/// `camera_points` holds, for each cell of the scan grid, the camera position that saw it.
pub fn depth_picture(
    camera_points: &[Option<[f32; 2]>],
    cells: [u32; 2],
    camera_size: [u32; 2],
) -> Option<ProjectorView> {
    let [w, h] = cells.map(|v| v as usize);
    let cell = 1.0 / w as f64;
    let [cam_w, cam_h] = camera_size.map(f64::from);
    let matches: Vec<Option<Match>> = camera_points
        .iter()
        .enumerate()
        .map(|(i, point)| {
            point.map(|[x, y]| Match {
                camera: [
                    (f64::from(x) - cam_w / 2.0) / cam_w,
                    (f64::from(y) - cam_h / 2.0) / cam_w,
                    1.0,
                ],
                projector: [
                    ((i % w) as f64 + 0.5) * cell - 0.5,
                    ((i / w) as f64 + 0.5 - h as f64 / 2.0) * cell,
                    1.0,
                ],
            })
        })
        .collect();

    let known: Vec<Match> = matches.iter().flatten().copied().collect();
    if known.len() < MIN_POINTS {
        return None;
    }
    let sample: Vec<Match> = known
        .iter()
        .step_by(known.len().div_ceil(SAMPLES))
        .copied()
        .collect();
    let mut random = Random(0x2545_F491);
    let geometry = geometry(&sample, cell, &mut random)?;

    let backdrop = backdrop(&sample, &geometry, cell, &mut random)?;
    let standout: Vec<Option<f64>> = matches
        .iter()
        .map(|m| m.and_then(|m| backdrop.distance(&unbend(&m, geometry.bend), &geometry, cell)))
        .collect();
    let mut sorted: Vec<f64> = standout
        .iter()
        .flatten()
        .copied()
        .filter(|d| *d > backdrop.tolerance)
        .collect();
    if sorted.len() < MIN_POINTS {
        return None;
    }
    sorted.sort_by(f64::total_cmp);
    let (far, near) = (0.0, sorted[(sorted.len() - 1) * NEAR_PERCENT / 100]);

    let (out_w, out_h) = (w.div_ceil(STEP), h.div_ceil(STEP));
    let mut rgba8 = Vec::with_capacity(out_w * out_h * 4);
    let mut window = Vec::new();
    for oy in 0..out_h {
        for ox in 0..out_w {
            let (cx, cy) = (ox * STEP, oy * STEP);
            window.clear();
            for y in cy.saturating_sub(WINDOW)..=(cy + WINDOW).min(h - 1) {
                for x in cx.saturating_sub(WINDOW)..=(cx + WINDOW).min(w - 1) {
                    window.extend(standout[y * w + x]);
                }
            }
            if window.len() < MIN_WINDOW_POINTS {
                rgba8.extend_from_slice(&[0, 0, 0, 0]);
                continue;
            }
            let middle = window.len() / 2;
            let (_, median, _) = window.select_nth_unstable_by(middle, f64::total_cmp);
            let level = ((*median - far) / (near - far)).clamp(0.0, 1.0);
            let gray = (level * 255.0).round() as u8;
            rgba8.extend_from_slice(&[gray, gray, gray, 255]);
        }
    }
    for _ in 0..FILL_PASSES {
        fill_holes(&mut rgba8, out_w, out_h);
    }
    Some(ProjectorView {
        width: out_w as u32,
        height: out_h as u32,
        rgba8,
    })
}

/// How the camera's view relates to the projector's.
struct Geometry {
    /// Lens bend of the camera, see [`unbend`].
    bend: f64,
    surface: Mat3,
    epipole: Vec3,
    /// Maps an (unbent) camera point to the line its projector point must lie on.
    lines: Mat3,
}

/// Tries lens bends and keeps the one that explains the most points. `None` when the best
/// explanation is a flat scene, or a camera that sits at the projector's lens.
fn geometry(sample: &[Match], cell: f64, random: &mut Random) -> Option<Geometry> {
    let mut best_flat = 0.0f64;
    let mut best: (f64, Option<Geometry>) = (0.0, None);
    let mut centre = 0.0;
    for (step, reach) in [(0.1, 5), (0.02, 5)] {
        let around = centre;
        for i in -reach..=reach {
            let bend = around + f64::from(i) * step;
            let straight: Vec<Match> = sample.iter().map(|m| unbend(m, bend)).collect();
            let Some((flat_score, score, geometry)) = fit(&straight, bend, cell, random) else {
                continue;
            };
            best_flat = best_flat.max(flat_score);
            if score > best.0 {
                best = (score, geometry);
                centre = bend;
            }
        }
    }
    // Lens bend on a flat wall looks just like depth, so the flat explanation goes first.
    if best_flat > best.0 * FLAT_SCORE_SHARE {
        return None;
    }
    best.1
}

/// Takes out lens bend: points move along their distance from the picture's centre.
fn unbend(m: &Match, bend: f64) -> Match {
    let [x, y, _] = m.camera;
    let scale = 1.0 / (1.0 + bend * (x * x + y * y));
    Match {
        camera: [x * scale, y * scale, 1.0],
        ..*m
    }
}

/// Best geometry for one lens bend. Returns how well a flat surface explains the sample, how well
/// the geometry does, and the geometry, which is `None` if too little stands out.
fn fit(
    sample: &[Match],
    bend: f64,
    cell: f64,
    random: &mut Random,
) -> Option<(f64, f64, Option<Geometry>)> {
    // Close points count nearly 1, points beyond the tolerance 0.
    let score = |error: &dyn Fn(&Match) -> f64| -> f64 {
        sample
            .iter()
            .map(|m| (1.0 - (error(m) / (LINE_TOLERANCE * cell)).powi(2)).max(0.0))
            .sum()
    };
    let surface = reference_surface(sample, cell, random)?;
    let flat_score = score(&|m| shift(&surface, m));
    let Some(epipole) = epipole(sample, &surface, cell, random) else {
        return Some((flat_score, flat_score, None));
    };

    let mut lines = mul_3x3(cross_matrix(epipole), surface);
    let mut lines_score = score(&|m| line_error(m, &lines));
    for _ in 0..6 {
        let near = sample
            .iter()
            .filter(|m| line_error(m, &lines) < LINE_TOLERANCE * cell);
        let Some(refined) = least_squares_lines(near) else {
            break;
        };
        let refined_score = score(&|m| line_error(m, &refined));
        if refined_score <= lines_score {
            break;
        }
        (lines, lines_score) = (refined, refined_score);
    }
    // All lines pass through the epipole, so it is perpendicular to every column.
    let columns: Mat3 = std::array::from_fn(|i| std::array::from_fn(|j| lines[j][i]));
    let geometry = Geometry {
        bend,
        surface,
        epipole: perpendicular(&columns),
        lines,
    };
    Some((flat_score, lines_score, Some(geometry)))
}

/// Camera-to-projector homography of the largest flat surface.
fn reference_surface(sample: &[Match], cell: f64, random: &mut Random) -> Option<Mat3> {
    let fits = |h: &Mat3, m: &Match| shift(h, m) < FLAT_TOLERANCE * cell;
    let mut best = (0, None);
    for _ in 0..ROUNDS {
        let four: [Match; 4] = std::array::from_fn(|_| sample[random.below(sample.len())]);
        let point = |p: Vec3| Point2D::new(p[0], p[1]);
        let h = compute_homography(
            four.map(|m| point(m.camera)),
            four.map(|m| point(m.projector)),
        );
        let count = sample.iter().filter(|m| fits(&h, m)).count();
        if count > best.0 {
            best = (count, Some(h));
        }
    }
    let mut h = best.1?;
    for _ in 0..3 {
        let flat = sample.iter().filter(|m| fits(&h, m));
        h = least_squares_homography(flat)?;
    }
    Some(h)
}

fn least_squares_homography<'a>(matches: impl Iterator<Item = &'a Match>) -> Option<Mat3> {
    let mut a = [[0.0; 8]; 8];
    let mut b = [0.0; 8];
    for m in matches {
        let [x, y, _] = m.camera;
        let [u, v, _] = m.projector;
        for (row, target) in [
            ([x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y], u),
            ([0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y], v),
        ] {
            for i in 0..8 {
                for j in 0..8 {
                    a[i][j] += row[i] * row[j];
                }
                b[i] += row[i] * target;
            }
        }
    }
    let s = solve_linear_system_8x8(a, b)?;
    Some([[s[0], s[1], s[2]], [s[3], s[4], s[5]], [s[6], s[7], 1.0]])
}

/// First estimate of the point all shifts aim at. `None` when too little stands out, or the shifts do not agree.
fn epipole(sample: &[Match], surface: &Mat3, cell: f64, random: &mut Random) -> Option<Vec3> {
    let off: Vec<&Match> = sample
        .iter()
        .filter(|m| shift(surface, m) > OFF_SURFACE * cell)
        .collect();
    if off.len() < 8 || (off.len() as f64) < sample.len() as f64 * MIN_OFF_SURFACE_SHARE {
        return None;
    }
    let line = |m: &Match| normalized(cross(transform(surface, m.camera), m.projector));
    let fits = |e: Vec3, m: &Match| {
        line_error(m, &mul_3x3(cross_matrix(e), *surface)) < LINE_TOLERANCE * cell
    };

    let mut best = (0, [0.0; 3]);
    for _ in 0..ROUNDS {
        let [a, b] = std::array::from_fn(|_| off[random.below(off.len())]);
        let e = normalized(cross(line(a), line(b)));
        let count = off.iter().filter(|m| fits(e, m)).count();
        if count > best.0 {
            best = (count, e);
        }
    }
    if (best.0 as f64) < off.len() as f64 * MIN_LINE_SHARE {
        return None;
    }

    Some(best.1)
}

/// The flat surface behind everything else.
struct Backdrop {
    /// 1 or -1, whichever makes nearer points stand out positively.
    side: f64,
    /// Its own stand-out from the geometry's surface, which varies evenly across the picture.
    plane: Vec3,
    /// Stand-out below which a point belongs to the backdrop.
    tolerance: f64,
}

impl Backdrop {
    fn distance(&self, m: &Match, geometry: &Geometry, cell: f64) -> Option<f64> {
        standout(m, geometry, cell).map(|k| self.side * k - dot(self.plane, m.camera))
    }
}

/// Finds the large flat surface with next to nothing behind it.
///
/// This also settles which way is "nearer", which the shifts alone cannot tell: they fit an
/// inside-out scene just as well, but there the walls would be in front of the furniture.
fn backdrop(
    sample: &[Match],
    geometry: &Geometry,
    cell: f64,
    random: &mut Random,
) -> Option<Backdrop> {
    let mut points = Vec::new();
    let mut per_shift = Vec::new();
    for m in sample.iter().map(|m| unbend(m, geometry.bend)) {
        let Some(k) = standout(&m, geometry, cell) else {
            continue;
        };
        points.push((m.camera, k));
        let shift = shift(&geometry.surface, &m);
        if shift > OFF_SURFACE * cell {
            per_shift.push(k.abs() / shift);
        }
    }
    if points.len() < 3 || per_shift.is_empty() {
        return None;
    }
    let middle = per_shift.len() / 2;
    let (_, per_shift, _) = per_shift.select_nth_unstable_by(middle, f64::total_cmp);
    let tolerance = *per_shift * BACKDROP_TOLERANCE * cell;

    let mut best = (f64::MIN, None);
    for side in [1.0, -1.0] {
        for _ in 0..ROUNDS * 2 {
            let three: [(Vec3, f64); 3] =
                std::array::from_fn(|_| points[random.below(points.len())]);
            let Some(plane) = plane_through(three.map(|(p, k)| (p, side * k))) else {
                continue;
            };
            let mut score = 0.0;
            for (p, k) in &points {
                let distance = side * k - dot(plane, *p);
                if distance.abs() < tolerance {
                    score += 1.0;
                } else if distance < 0.0 {
                    score -= BEHIND_PENALTY;
                }
            }
            if score > best.0 {
                let found = Backdrop {
                    side,
                    plane,
                    tolerance,
                };
                best = (score, Some(found));
            }
        }
    }
    best.1
}

/// The `v` for which `dot(v, p)` is the given value at each of three points.
fn plane_through(points: [(Vec3, f64); 3]) -> Option<Vec3> {
    let [(a, x), (b, y), (c, z)] = points;
    let (bc, ca, ab) = (cross(b, c), cross(c, a), cross(a, b));
    let size = dot(a, bc);
    (size.abs() > 1e-4).then(|| std::array::from_fn(|i| (x * bc[i] + y * ca[i] + z * ab[i]) / size))
}

/// How far a point stands out from the surface, in arbitrary units, or `None` if misread.
fn standout(m: &Match, geometry: &Geometry, cell: f64) -> Option<f64> {
    if line_error(m, &geometry.lines) > LINE_TOLERANCE * cell {
        return None;
    }
    // projector ~ surface * camera + k * epipole, solved for k.
    let a = cross(m.projector, transform(&geometry.surface, m.camera));
    let b = cross(m.projector, geometry.epipole);
    let size = dot(b, b);
    (size > 1e-6).then(|| -dot(a, b) / size)
}

/// Distance between the projector point and the line it must lie on.
fn line_error(m: &Match, lines: &Mat3) -> f64 {
    let l = transform(lines, m.camera);
    let size = l[0].hypot(l[1]);
    if size < 1e-12 {
        return f64::MAX;
    }
    dot(l, m.projector).abs() / size
}

/// Fits the camera-point-to-line map to matches directly (the "eight point" method).
fn least_squares_lines<'a>(matches: impl Iterator<Item = &'a Match>) -> Option<Mat3> {
    // Brings coordinates to about 1, which keeps the fit well balanced.
    const SCALE: Vec3 = [4.0, 4.0, 1.0];
    let mut sum = [[0.0; 9]; 9];
    let mut count = 0;
    for m in matches {
        let row: [f64; 9] = std::array::from_fn(|i| {
            m.projector[i / 3] * SCALE[i / 3] * m.camera[i % 3] * SCALE[i % 3]
        });
        for i in 0..9 {
            for j in 0..9 {
                sum[i][j] += row[i] * row[j];
            }
        }
        count += 1;
    }
    if count < 16 {
        return None;
    }
    let v = smallest_eigenvector(sum);
    Some(std::array::from_fn(|i| {
        std::array::from_fn(|j| v[i * 3 + j] * SCALE[i] * SCALE[j])
    }))
}

/// Jacobi rotations on a symmetric matrix.
fn smallest_eigenvector(mut a: [[f64; 9]; 9]) -> [f64; 9] {
    let mut v: [[f64; 9]; 9] =
        std::array::from_fn(|i| std::array::from_fn(|j| f64::from(u8::from(i == j))));
    for _ in 0..30 {
        for p in 0..9 {
            for q in p + 1..9 {
                if a[p][q].abs() < 1e-300 {
                    continue;
                }
                let theta = (a[q][q] - a[p][p]) / (2.0 * a[p][q]);
                let t = theta.signum() / (theta.abs() + theta.hypot(1.0));
                let c = 1.0 / t.hypot(1.0);
                let s = t * c;
                for row in &mut a {
                    (row[p], row[q]) = (c * row[p] - s * row[q], s * row[p] + c * row[q]);
                }
                for k in 0..9 {
                    (a[p][k], a[q][k]) = (c * a[p][k] - s * a[q][k], s * a[p][k] + c * a[q][k]);
                    (v[k][p], v[k][q]) = (c * v[k][p] - s * v[k][q], s * v[k][p] + c * v[k][q]);
                }
            }
        }
    }
    let smallest = (0..9)
        .min_by(|&i, &j| a[i][i].total_cmp(&a[j][j]))
        .unwrap_or(0);
    v.map(|row| row[smallest])
}

/// The direction most perpendicular to all rows.
fn perpendicular(rows: &Mat3) -> Vec3 {
    [(0, 1), (0, 2), (1, 2)]
        .map(|(i, j)| cross(rows[i], rows[j]))
        .into_iter()
        .max_by(|a, b| dot(*a, *a).total_cmp(&dot(*b, *b)))
        .map_or([0.0; 3], normalized)
}

/// Matrix that multiplies like `cross(v, _)`.
fn cross_matrix(v: Vec3) -> Mat3 {
    [[0.0, -v[2], v[1]], [v[2], 0.0, -v[0]], [-v[1], v[0], 0.0]]
}

/// Distance between where the surface predicts the projector point and where it is.
fn shift(surface: &Mat3, m: &Match) -> f64 {
    let p = transform(surface, m.camera);
    if p[2] <= 1e-9 {
        return f64::MAX;
    }
    (p[0] / p[2] - m.projector[0]).hypot(p[1] / p[2] - m.projector[1])
}

fn transform(m: &Mat3, v: Vec3) -> Vec3 {
    m.map(|row| dot(row, v))
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalized(v: Vec3) -> Vec3 {
    let size = dot(v, v).sqrt().max(1e-300);
    v.map(|c| c / size)
}

/// Small repeatable generator, so the same scan always gives the same depth.
struct Random(u64);

impl Random {
    fn below(&mut self, limit: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 11) % limit as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELLS: [u32; 2] = [480, 270];
    const CAMERA: [u32; 2] = [1920, 1080];

    /// Distance from the projector of what its ray at centred grid position `(u, v)` hits.
    fn scene(u: f64, v: f64) -> f64 {
        if (-0.3..-0.1).contains(&u) && v.abs() < 0.15 {
            2.4
        } else if (0.1..0.3).contains(&u) && v.abs() < 0.15 {
            1.8
        } else {
            3.0
        }
    }

    /// What a camera `offset` metres beside the projector sees, with a tilted aim, reading noise
    /// and some misread cells. The projector picture is keystoned.
    fn film(offset: [f64; 2]) -> Vec<Option<[f32; 2]>> {
        let (sin, cos) = (-offset[0] / 3.0).atan().sin_cos();
        let mut random = Random(99);
        let mut points = Vec::new();
        for cy in 0..CELLS[1] {
            for cx in 0..CELLS[0] {
                let u = (f64::from(cx) + 0.5) / 480.0 - 0.5;
                let v = (f64::from(cy) + 0.5 - 135.0) / 480.0;
                // Undo the keystone to get the ray that really leaves the projector.
                let k = 1.0 + 0.2 * v;
                let (ku, kv) = (u / k, v / k);
                let z = scene(u, v);
                let p = [ku * z / 1.2 - offset[0], kv * z / 1.2 - offset[1], z];
                let p = [cos * p[0] + -sin * p[2], p[1], sin * p[0] + cos * p[2]];
                let noise = |r: &mut Random| r.below(100) as f64 / 100.0 - 0.5;
                let x = 960.0 + 1500.0 * p[0] / p[2] + noise(&mut random);
                let y = 540.0 + 1500.0 * p[1] / p[2] + noise(&mut random);
                points.push(match random.below(20) {
                    0 => None,
                    1 => Some([random.below(1920) as f32, random.below(1080) as f32]),
                    _ => Some([x as f32, y as f32]),
                });
            }
        }
        points
    }

    #[test]
    fn nearer_things_come_out_brighter() {
        // Camera to the right, to the left, and above.
        for offset in [[0.5, 0.0], [-0.5, 0.1], [0.05, -0.5]] {
            let picture = depth_picture(&film(offset), CELLS, CAMERA).expect("depth");
            let level = |cx: u32, cy: u32| {
                let at = ((cy / 2 * picture.width + cx / 2) * 4) as usize;
                assert_eq!(picture.rgba8[at + 3], 255, "hole at {cx},{cy}");
                picture.rgba8[at]
            };
            let (wall, middle, near) = (level(240, 135), level(144, 135), level(336, 135));
            assert!(wall < 40, "wall {wall} for {offset:?}");
            assert!(middle > wall + 60, "middle {middle} for {offset:?}");
            assert!(near > middle + 60, "near {near} for {offset:?}");
            assert!(level(20, 20) < 40 && level(460, 250) < 40);
        }
    }

    #[test]
    fn flat_wall_through_a_bent_lens_gives_no_depth() {
        let mut random = Random(5);
        let points: Vec<_> = (0..1920 * 1080)
            .map(|i| {
                let x = f64::from(i % 1920) / 1920.0 - 0.5;
                let y = (f64::from(i / 1920) - 540.0) / 1920.0;
                let (x, y) = (x / (1.0 + 0.1 * x), y / (1.0 + 0.1 * x));
                let lens = 3840.0 * (1.0 - 0.2 * (x * x + y * y));
                let noise = random.below(100) as f64 / 50.0 - 1.0;
                Some([
                    (1920.0 + x * lens + noise) as f32,
                    (1080.0 + y * lens - noise) as f32,
                ])
            })
            .collect();
        assert!(depth_picture(&points, [1920, 1080], [3840, 2160]).is_none());
    }

    #[test]
    fn camera_beside_the_lens_gives_no_depth() {
        assert!(depth_picture(&film([0.002, 0.0]), CELLS, CAMERA).is_none());
    }

    /// Distance along the ray `(dx, dy, 1)` to a room corner with a cabinet and a bumpy tree,
    /// and which of them it hits.
    fn room(dx: f64, dy: f64, random: &mut Random) -> (f64, &'static str) {
        let mut hit = (3.0 / (1.0 - 0.3 * dx), "wall");
        // The right-hand wall comes towards the viewer from the corner at x = 1.
        let side = 4.8 / (1.0 + 1.5 * dx);
        if side > 0.0 && side < hit.0 {
            hit = (side, "side");
        }
        if dy < 0.0 && -0.9 / dy < hit.0 {
            hit = (-0.9 / dy, "ceiling");
        }
        let (x, y) = (dx * 2.6, dy * 2.6);
        if (-1.0..0.0).contains(&x) && y > 0.2 {
            hit = (2.6, "cabinet");
        }
        let (x, y) = (dx * 2.3 - 0.45, dy * 2.3);
        let radius = 0.35 * (y + 0.6);
        if y > -0.6 && x.abs() < radius {
            let bulge = (radius * radius - x * x).sqrt();
            hit = (2.5 - bulge - random.below(100) as f64 * 0.0006, "tree");
        }
        hit
    }

    /// Camera position from the projector (right, down, forward) and lens bend, and -1 for
    /// a camera mounted upside down.
    const ROOMS: [([f64; 3], f64, f64); 4] = [
        ([0.4, 0.0, 0.0], -0.4, 1.0),
        ([-0.3, 0.1, -0.5], 0.1, 1.0),
        ([-0.06, 0.0, 0.1], -0.2, 1.0),
        ([0.05, -0.2, 0.05], -0.25, -1.0),
    ];

    #[test]
    fn finds_a_tree_in_a_room_corner_through_a_bent_lens() {
        const CELLS: [u32; 2] = [1920, 1080];
        const CAMERA: [u32; 2] = [3840, 2160];
        for (offset, bend, up) in ROOMS {
            let mut random = Random(7);
            let (sin, cos) = (-offset[0] / 3.0f64).atan().sin_cos();
            let mut points = Vec::new();
            let mut kinds = Vec::new();
            for cy in 0..CELLS[1] {
                for cx in 0..CELLS[0] {
                    let u = (f64::from(cx) + 0.5) / 1920.0 - 0.5;
                    let v = (f64::from(cy) + 0.5 - 540.0) / 1920.0;
                    let k = 1.0 + 0.2 * v;
                    let (dx, dy) = (u / k / 1.2, v / k / 1.2);
                    let (z, kind) = room(dx, dy, &mut random);
                    let p = [dx * z - offset[0], dy * z - offset[1], z - offset[2]];
                    let p = [cos * p[0] - sin * p[2], p[1], sin * p[0] + cos * p[2]];
                    let (x, y) = (p[0] / p[2] * 0.6, p[1] / p[2] * 0.6);
                    let lens = 1.0 + bend * (x * x + y * y);
                    let noise = |r: &mut Random| r.below(100) as f64 / 50.0 - 1.0;
                    let x = 1920.0 + 3840.0 * up * x * lens + noise(&mut random);
                    let y = 1080.0 + 3840.0 * up * y * lens + noise(&mut random);
                    kinds.push(kind);
                    points.push(match random.below(15) {
                        0 => None,
                        1 => Some([random.below(3840) as f32, random.below(2160) as f32]),
                        _ => Some([x as f32, y as f32]),
                    });
                }
            }
            let picture = depth_picture(&points, CELLS, CAMERA).expect("depth");
            let mean = |kind: &str| {
                let (mut sum, mut known, mut all) = (0.0, 0.0, 0.0);
                for (i, _) in kinds.iter().enumerate().filter(|(_, k)| **k == kind) {
                    let (x, y) = (i as u32 % CELLS[0], i as u32 / CELLS[0]);
                    let at = ((y / 2 * picture.width + x / 2) * 4) as usize;
                    all += 1.0;
                    if picture.rgba8[at + 3] == 255 {
                        known += 1.0;
                        sum += f64::from(picture.rgba8[at]);
                    }
                }
                (sum / known, known / all)
            };
            let seen = ["wall", "cabinet", "tree"].map(mean);
            assert!(seen.iter().all(|s| s.1 > 0.9), "holes: {seen:?}");
            assert!(seen[1].0 > seen[0].0 + 25.0, "cabinet: {seen:?}");
            assert!(seen[2].0 > seen[1].0 + 10.0, "tree: {seen:?}");
        }
    }
}
