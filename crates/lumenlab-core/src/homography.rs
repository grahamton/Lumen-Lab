//! Projective homography solver, viewport output rectangle calculation, and
//! calibration warp guide line generation (ported from `src/utils/projectionMapping.js`).

use serde::{Deserialize, Serialize};

const EPSILON: f64 = 1e-8;

/// 2D point in either normalized `[0, 1]` or pixel coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point2D {
    pub x: f64,
    pub y: f64,
}

impl Point2D {
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }

    pub const fn to_f32_array(self) -> [f32; 2] {
        [self.x as f32, self.y as f32]
    }
}

/// Centered output rectangle inside a viewport.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct OutputRect {
    pub width: f64,
    pub height: f64,
    pub left: f64,
    pub top: f64,
}

impl OutputRect {
    pub const fn to_f32_array(self) -> [f32; 4] {
        [
            self.left as f32,
            self.top as f32,
            self.width as f32,
            self.height as f32,
        ]
    }
}

/// Axis for calibration warp guide polylines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuideAxis {
    Vertical,
    Horizontal,
}

/// Identity 3x3 row-major homography matrix.
pub const IDENTITY_3X3: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// Identity 4x4 column-major CSS `matrix3d` array.
pub const IDENTITY_4X4: [f64; 16] = [
    1.0, 0.0, 0.0, 0.0, // col 0
    0.0, 1.0, 0.0, 0.0, // col 1
    0.0, 0.0, 1.0, 0.0, // col 2
    0.0, 0.0, 0.0, 1.0, // col 3
];

/// Clamps `value` to `[0.0, 1.0]`.
pub fn clamp01(value: f64) -> f64 {
    value.clamp(0.0, 1.0)
}

/// Computes the aspect-ratio-fitted output rectangle centered inside a viewport.
pub fn get_output_rect(
    viewport_width: f64,
    viewport_height: f64,
    canvas_width: f64,
    canvas_height: f64,
    canvas_aspect: &str,
) -> OutputRect {
    if viewport_width <= 0.0 || viewport_height <= 0.0 {
        return OutputRect::default();
    }

    if canvas_aspect == "free" {
        return OutputRect {
            width: viewport_width,
            height: viewport_height,
            left: 0.0,
            top: 0.0,
        };
    }

    let safe_h = if canvas_height.abs() < EPSILON {
        1.0
    } else {
        canvas_height
    };
    let target_aspect = canvas_width / safe_h;
    let window_aspect = viewport_width / viewport_height;

    if window_aspect > target_aspect {
        let width = viewport_height * target_aspect;
        OutputRect {
            width,
            height: viewport_height,
            left: (viewport_width - width) / 2.0,
            top: 0.0,
        }
    } else {
        let height = viewport_width / target_aspect;
        OutputRect {
            width: viewport_width,
            height,
            left: 0.0,
            top: (viewport_height - height) / 2.0,
        }
    }
}

/// Returns the 4 corner points `[TL, TR, BR, BL]` of an `OutputRect`.
pub fn get_rect_points(rect: OutputRect) -> [Point2D; 4] {
    [
        Point2D::new(rect.left, rect.top),
        Point2D::new(rect.left + rect.width, rect.top),
        Point2D::new(rect.left + rect.width, rect.top + rect.height),
        Point2D::new(rect.left, rect.top + rect.height),
    ]
}

/// Normalizes a viewport pixel point into `[0, 1] x [0, 1]`.
pub fn normalize_viewport_point(
    point: Point2D,
    viewport_width: f64,
    viewport_height: f64,
) -> Point2D {
    Point2D::new(
        clamp01(point.x / viewport_width.max(1.0)),
        clamp01(point.y / viewport_height.max(1.0)),
    )
}

/// Converts a normalized `[0, 1]` point into viewport pixels.
pub fn denormalize_viewport_point(
    point: Point2D,
    viewport_width: f64,
    viewport_height: f64,
) -> Point2D {
    Point2D::new(
        clamp01(point.x) * viewport_width,
        clamp01(point.y) * viewport_height,
    )
}

/// Turns a viewport pixel point into a point of the picture in `rect`: 0 to 1 on the picture,
/// and beyond that in the black bars around it.
pub fn point_in_rect(point: Point2D, rect: OutputRect) -> Point2D {
    Point2D::new(
        (point.x - rect.left) / rect.width.max(1.0),
        (point.y - rect.top) / rect.height.max(1.0),
    )
}

/// Turns the line up corners, which are relative to the picture, into viewport pixels. `None`
/// leaves the picture as it is.
pub fn get_projection_target_points(
    corners: Option<&[Point2D; 4]>,
    rect: OutputRect,
) -> [Point2D; 4] {
    match corners {
        Some(corners) => corners
            .map(|p| Point2D::new(rect.left + p.x * rect.width, rect.top + p.y * rect.height)),
        None => get_rect_points(rect),
    }
}

/// Solves an 8x8 linear system `A x = b` via Gauss-Jordan elimination with partial pivoting.
pub fn solve_linear_system_8x8(matrix: [[f64; 8]; 8], vector: [f64; 8]) -> Option<[f64; 8]> {
    let mut rows = [[0.0_f64; 9]; 8];
    for r in 0..8 {
        rows[r][..8].copy_from_slice(&matrix[r]);
        rows[r][8] = vector[r];
    }

    for col in 0..8 {
        let mut pivot_row = col;
        for row in (col + 1)..8 {
            if rows[row][col].abs() > rows[pivot_row][col].abs() {
                pivot_row = row;
            }
        }

        if rows[pivot_row][col].abs() < EPSILON {
            return None;
        }

        if pivot_row != col {
            rows.swap(col, pivot_row);
        }

        let pivot = rows[col][col];
        for cell in &mut rows[col][col..=8] {
            *cell /= pivot;
        }

        for row in 0..8 {
            if row == col {
                continue;
            }
            let factor = rows[row][col];
            if factor.abs() < EPSILON {
                continue;
            }
            for idx in col..=8 {
                rows[row][idx] -= factor * rows[col][idx];
            }
        }
    }

    let mut solution = [0.0_f64; 8];
    for r in 0..8 {
        solution[r] = rows[r][8];
    }
    Some(solution)
}

/// Computes the 3x3 row-major projective homography mapping `source` corners to `target` corners.
///
/// Returns `IDENTITY_3X3` if the quad configuration is degenerate/singular.
pub fn compute_homography(source: [Point2D; 4], target: [Point2D; 4]) -> [[f64; 3]; 3] {
    let mut matrix = [[0.0_f64; 8]; 8];
    let mut vector = [0.0_f64; 8];

    for i in 0..4 {
        let x = source[i].x;
        let y = source[i].y;
        let tx = target[i].x;
        let ty = target[i].y;

        matrix[i * 2] = [x, y, 1.0, 0.0, 0.0, 0.0, -tx * x, -tx * y];
        vector[i * 2] = tx;

        matrix[i * 2 + 1] = [0.0, 0.0, 0.0, x, y, 1.0, -ty * x, -ty * y];
        vector[i * 2 + 1] = ty;
    }

    let Some([a, b, c, d, e, f, g, h]) = solve_linear_system_8x8(matrix, vector) else {
        return IDENTITY_3X3;
    };

    [[a, b, c], [d, e, f], [g, h, 1.0]]
}

/// Computes the column-major 4x4 projective matrix matching `computeProjectiveMatrix` in JS.
pub fn compute_projective_matrix_4x4(source: [Point2D; 4], target: [Point2D; 4]) -> [f64; 16] {
    let h = compute_homography(source, target);
    [
        h[0][0], h[1][0], 0.0, h[2][0], // col 0
        h[0][1], h[1][1], 0.0, h[2][1], // col 1
        0.0, 0.0, 1.0, 0.0, // col 2
        h[0][2], h[1][2], 0.0, h[2][2], // col 3
    ]
}

/// Inverts a 3x3 row-major matrix, returning `None` if singular (`|det| < EPSILON`).
pub fn invert_3x3(m: [[f64; 3]; 3]) -> Option<[[f64; 3]; 3]> {
    let a = m[0][0];
    let b = m[0][1];
    let c = m[0][2];
    let d = m[1][0];
    let e = m[1][1];
    let f = m[1][2];
    let g = m[2][0];
    let h = m[2][1];
    let i = m[2][2];

    let c00 = e * i - f * h;
    let c01 = -(d * i - f * g);
    let c02 = d * h - e * g;

    let det = a * c00 + b * c01 + c * c02;
    if det.abs() < EPSILON {
        return None;
    }
    let inv_det = 1.0 / det;

    let c10 = -(b * i - c * h);
    let c11 = a * i - c * g;
    let c12 = -(a * h - b * g);

    let c20 = b * f - c * e;
    let c21 = -(a * f - c * d);
    let c22 = a * e - b * d;

    Some([
        [c00 * inv_det, c10 * inv_det, c20 * inv_det],
        [c01 * inv_det, c11 * inv_det, c21 * inv_det],
        [c02 * inv_det, c12 * inv_det, c22 * inv_det],
    ])
}

/// Multiplies two 3x3 row-major matrices (`a * b`).
pub fn mul_3x3(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut out = [[0.0_f64; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

/// Applies a 3x3 row-major homography matrix to a 2D point.
pub fn apply_homography(m: [[f64; 3]; 3], x: f64, y: f64) -> Point2D {
    let w = m[2][0] * x + m[2][1] * y + m[2][2];
    if w.abs() < EPSILON {
        return Point2D::default();
    }
    Point2D::new(
        (m[0][0] * x + m[0][1] * y + m[0][2]) / w,
        (m[1][0] * x + m[1][1] * y + m[1][2]) / w,
    )
}

/// Whether `p` is inside a polygon, which can have any shape.
pub fn point_in_polygon(polygon: &[Point2D], p: Point2D) -> bool {
    let mut inside = false;
    for (i, a) in polygon.iter().enumerate() {
        let b = polygon[(i + polygon.len() - 1) % polygon.len()];
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
    }
    inside
}

/// Applies a column-major 4x4 projective matrix to a 2D point.
pub fn apply_projective_matrix_4x4(m: &[f64; 16], x: f64, y: f64) -> Point2D {
    let w = m[3] * x + m[7] * y + m[15];
    if w.abs() < EPSILON {
        return Point2D::default();
    }
    Point2D::new(
        (m[0] * x + m[4] * y + m[12]) / w,
        (m[1] * x + m[5] * y + m[13]) / w,
    )
}

/// Converts a 3x3 `f64` homography to `f32` for GPU uniform upload.
pub fn homography_to_f32(m: [[f64; 3]; 3]) -> [[f32; 3]; 3] {
    [
        [m[0][0] as f32, m[0][1] as f32, m[0][2] as f32],
        [m[1][0] as f32, m[1][1] as f32, m[1][2] as f32],
        [m[2][0] as f32, m[2][1] as f32, m[2][2] as f32],
    ]
}

/// Bilinearly interpolates a point inside a 4-corner quad `[TL, TR, BR, BL]`.
pub fn bilinear_point(corners: [Point2D; 4], u: f64, v: f64) -> Point2D {
    let [tl, tr, br, bl] = corners;
    let om_u = 1.0 - u;
    let om_v = 1.0 - v;
    Point2D::new(
        tl.x * om_u * om_v + tr.x * u * om_v + br.x * u * v + bl.x * om_u * v,
        tl.y * om_u * om_v + tr.y * u * om_v + br.y * u * v + bl.y * om_u * v,
    )
}

/// Generates a single bilinearly-sampled guide polyline across the quad along `axis` at `progress`.
pub fn build_warp_guide_polyline(
    corners: [Point2D; 4],
    axis: GuideAxis,
    progress: f64,
    segments: usize,
) -> Vec<Point2D> {
    let segs = segments.max(1);
    let mut points = Vec::with_capacity(segs + 1);
    for step in 0..=segs {
        let t = step as f64 / segs as f64;
        let pt = match axis {
            GuideAxis::Vertical => bilinear_point(corners, progress, t),
            GuideAxis::Horizontal => bilinear_point(corners, t, progress),
        };
        points.push(pt);
    }
    points
}

/// Generates interior vertical & horizontal warp guide lines for a calibration quad.
///
/// With `subdivisions = 4` (matching `ProjectionCalibrationOverlay.jsx`), returns 6 polylines
/// (vertical and horizontal at `1/4`, `2/4`, `3/4`).
pub fn build_warp_guide_lines(
    corners: [Point2D; 4],
    subdivisions: usize,
    segments: usize,
) -> Vec<Vec<Point2D>> {
    if subdivisions < 2 {
        return Vec::new();
    }
    let mut lines = Vec::with_capacity((subdivisions - 1) * 2);
    for step in 1..subdivisions {
        let progress = step as f64 / subdivisions as f64;
        lines.push(build_warp_guide_polyline(
            corners,
            GuideAxis::Vertical,
            progress,
            segments,
        ));
        lines.push(build_warp_guide_polyline(
            corners,
            GuideAxis::Horizontal,
            progress,
            segments,
        ));
    }
    lines
}
