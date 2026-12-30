//! Takes photos apart, to find the idea for a pattern: main colors, light and dark, shapes and close-ups.
use std::collections::HashMap;

use image::{DynamicImage, ImageDecoder, ImageReader, RgbImage, imageops};

use crate::tools::{busiest, save};

/// Main colors to look for.
const COLORS: usize = 6;
/// How high the photo is while its shapes are traced.
const TRACED: u32 = 360;
/// Pieces with fewer pixels than this are left out.
const SMALLEST: usize = 14;

/// Saves an upright copy, a sheet and the traced shapes of every photo.
pub fn study(folder: &str, photos: &[String]) {
    std::fs::create_dir_all(folder).unwrap();
    for (i, path) in photos.iter().enumerate() {
        println!("photo {}: {path}", i + 1);
        let photo = open(path);
        // A new file, so that it has no place or camera data in it.
        save(
            &DynamicImage::ImageRgb8(photo.clone()).to_rgba8(),
            &format!("{folder}/photo-{}.png", i + 1),
        );
        let width = (photo.width() * TRACED / photo.height()).max(1);
        let small = imageops::thumbnail(&photo, width, TRACED);
        let small = imageops::blur(&small, 1.0);
        let (colors, places) = main_colors(&small);
        report(&colors, &places, width as usize);
        let svg = format!("{folder}/shapes-{}.svg", i + 1);
        std::fs::write(&svg, shapes(&colors, &places, width as usize)).unwrap();
        println!("{svg}");
        save(
            &sheet(&photo, &colors, &places, width),
            &format!("{folder}/study-{}.png", i + 1),
        );
    }
}

/// The photo the right way up, at most 1080 high.
fn open(path: &str) -> RgbImage {
    let mut decoder = ImageReader::open(path)
        .and_then(ImageReader::with_guessed_format)
        .expect("a photo")
        .into_decoder()
        .expect("a JPG, PNG or WebP. Convert others first, for example with ffmpeg");
    let turned = decoder.orientation().expect("a photo");
    let mut photo = DynamicImage::from_decoder(decoder).expect("a photo");
    photo.apply_orientation(turned);
    if photo.height() > 1080 {
        photo = photo.resize(u32::MAX, 1080, imageops::FilterType::Lanczos3);
    }
    photo.to_rgb8()
}

/// A color as the eye sees it (Oklab), so that distances between colors make sense.
fn seen(rgb: [u8; 3]) -> [f32; 3] {
    let [r, g, b] = rgb.map(|v| {
        let v = f32::from(v) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn nearest(color: [f32; 3], among: &[[f32; 3]]) -> usize {
    (0..among.len())
        .min_by(|a, b| apart(color, among[*a]).total_cmp(&apart(color, among[*b])))
        .unwrap()
}

/// The main colors, the most common one first, and which of them every pixel has.
fn main_colors(photo: &RgbImage) -> (Vec<[u8; 3]>, Vec<usize>) {
    // Pixels that look about the same count as one color. A color that is a hundred times as common only
    // counts ten times as much, or a dark background would take all the places from a small bright accent.
    let mut alike: HashMap<[u8; 3], ([f32; 3], f32)> = HashMap::new();
    for pixel in photo.pixels() {
        let (sum, count) = alike.entry(pixel.0.map(|v| v / 12)).or_default();
        let color = seen(pixel.0);
        (0..3).for_each(|i| sum[i] += color[i]);
        *count += 1.0;
    }
    let mut colors: Vec<([f32; 3], f32)> = alike
        .into_values()
        .map(|(sum, count)| (sum.map(|v| v / count), count.sqrt()))
        .collect();
    // In the same order every time.
    colors.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0[0].total_cmp(&b.0[0])));
    // Start with common colors that are far apart.
    let mut middles = vec![colors[0].0];
    while middles.len() < COLORS.min(colors.len()) {
        let far =
            |(c, weight): &([f32; 3], f32)| apart(*c, middles[nearest(*c, &middles)]) * weight;
        let next = colors
            .iter()
            .max_by(|a, b| far(a).total_cmp(&far(b)))
            .unwrap();
        middles.push(next.0);
    }
    for _ in 0..24 {
        let mut sums = vec![([0.0; 3], 0.0); middles.len()];
        for (color, weight) in &colors {
            let (sum, count) = &mut sums[nearest(*color, &middles)];
            (0..3).for_each(|i| sum[i] += color[i] * weight);
            *count += weight;
        }
        for (middle, (sum, count)) in middles.iter_mut().zip(sums) {
            if count > 0.0 {
                *middle = sum.map(|v| v / count);
            }
        }
    }
    let pixels: Vec<[f32; 3]> = photo.pixels().map(|p| seen(p.0)).collect();
    let places: Vec<usize> = pixels.iter().map(|c| nearest(*c, &middles)).collect();
    let count = |n: usize| places.iter().filter(|at| **at == n).count();
    let mut order: Vec<usize> = (0..middles.len()).filter(|n| count(*n) > 0).collect();
    order.sort_by_key(|n| std::cmp::Reverse(count(*n)));
    // The real pixel nearest to each middle, as an average looks dull.
    let found = order
        .iter()
        .map(|n| {
            let at = nearest(middles[*n], &pixels) as u32;
            photo.get_pixel(at % photo.width(), at / photo.width()).0
        })
        .collect();
    let places = places
        .iter()
        .map(|at| order.iter().position(|n| n == at).unwrap())
        .collect();
    (found, places)
}

fn report(colors: &[[u8; 3]], places: &[usize], width: usize) {
    for (n, color) in colors.iter().enumerate() {
        let part = places.iter().filter(|at| **at == n).count() as f64 / places.len() as f64;
        let [r, g, b] = color.map(|v| f32::from(v) / 255.0);
        println!(
            "  {:4.1}% #{:02x}{:02x}{:02x}  vec3<f32>({r:.2}, {g:.2}, {b:.2})",
            part * 100.0,
            color[0],
            color[1],
            color[2]
        );
    }
    let mut sizes = pieces(places, width);
    sizes.retain(|size| *size >= SMALLEST);
    sizes.sort_unstable();
    // As wide as a circle of the same area.
    let wide = |part: f64| {
        let size = sizes[((sizes.len() - 1) as f64 * part) as usize] as f64;
        (size / std::f64::consts::PI).sqrt() * 200.0 / f64::from(TRACED)
    };
    if !sizes.is_empty() {
        println!(
            "  {} shapes, in % of the height: smallest {:.1}, middle {:.1}, large (top tenth) {:.1}, largest {:.1}",
            sizes.len(),
            wide(0.0),
            wide(0.5),
            wide(0.9),
            wide(1.0)
        );
    }
}

/// How many pixels every connected piece of one color has.
fn pieces(places: &[usize], width: usize) -> Vec<usize> {
    let mut done = vec![false; places.len()];
    let mut sizes = Vec::new();
    for start in 0..places.len() {
        if done[start] {
            continue;
        }
        done[start] = true;
        let (mut open, mut size) = (vec![start], 0);
        while let Some(at) = open.pop() {
            size += 1;
            let x = at % width;
            let beside = [
                (x > 0).then(|| at - 1),
                (x + 1 < width).then(|| at + 1),
                at.checked_sub(width),
                Some(at + width).filter(|at| *at < places.len()),
            ];
            for next in beside.into_iter().flatten() {
                if !done[next] && places[next] == places[start] {
                    done[next] = true;
                    open.push(next);
                }
            }
        }
        sizes.push(size);
    }
    sizes
}

/// The shapes of every color as curves, 1000 high.
fn shapes(colors: &[[u8; 3]], places: &[usize], width: usize) -> String {
    let scale = 1000.0 / TRACED as f32;
    let [w, h] = [width as f32 * scale, 1000.0];
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {w:.0} {h:.0}\">\n<rect width=\"100%\" height=\"100%\" fill=\"{}\"/>\n",
        hex(colors[0])
    );
    for (n, color) in colors.iter().enumerate().skip(1) {
        let mut path = String::new();
        for outline in outlines(places, width, n) {
            let points = simpler(&outline, 0.8);
            if points.len() < 3 {
                continue;
            }
            // Curves from middle to middle, with the corners pulling at them.
            let middle = |i: usize| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                [0, 1].map(|k| (a[k] + b[k]) * 0.5 * scale)
            };
            let [x, y] = middle(points.len() - 1);
            path += &format!("M{x:.1} {y:.1}");
            for (i, point) in points.iter().enumerate() {
                let ([cx, cy], [x, y]) = (point.map(|v| v * scale), middle(i));
                path += &format!("Q{cx:.1} {cy:.1} {x:.1} {y:.1}");
            }
            path += "Z";
        }
        let color = hex(*color);
        // The thin line closes the gaps between neighbors.
        svg += &format!(
            "<path fill=\"{color}\" stroke=\"{color}\" fill-rule=\"evenodd\" d=\"{path}\"/>\n"
        );
    }
    svg + "</svg>\n"
}

/// The closed outlines of all shapes with color `n`, along the sides of the pixels.
fn outlines(places: &[usize], width: usize, n: usize) -> Vec<Vec<[f32; 2]>> {
    let height = places.len() / width;
    let is = |x: i32, y: i32| {
        (0..width as i32).contains(&x)
            && (0..height as i32).contains(&y)
            && places[y as usize * width + x as usize] == n
    };
    let mut sides: HashMap<[i32; 2], Vec<[i32; 2]>> = HashMap::new();
    let mut starts = Vec::new();
    for y in 0..height as i32 {
        for x in 0..width as i32 {
            if !is(x, y) {
                continue;
            }
            // Around the pixel, always the same way.
            for (other, from, to) in [
                ([x, y - 1], [x, y], [x + 1, y]),
                ([x + 1, y], [x + 1, y], [x + 1, y + 1]),
                ([x, y + 1], [x + 1, y + 1], [x, y + 1]),
                ([x - 1, y], [x, y + 1], [x, y]),
            ] {
                if !is(other[0], other[1]) {
                    sides.entry(from).or_default().push(to);
                    starts.push(from);
                }
            }
        }
    }
    let mut found = Vec::new();
    for start in starts {
        let mut outline = Vec::new();
        let mut at = start;
        while let Some(next) = sides.get_mut(&at).and_then(Vec::pop) {
            outline.push(at.map(|v| v as f32));
            at = next;
        }
        let area: f32 = (0..outline.len())
            .map(|i| {
                let (a, b): ([f32; 2], [f32; 2]) = (outline[i], outline[(i + 1) % outline.len()]);
                a[0] * b[1] - b[0] * a[1]
            })
            .sum();
        if area.abs() * 0.5 >= SMALLEST as f32 {
            found.push(outline);
        }
    }
    found
}

/// Leaves out the points that a closed outline can do without, within `most` pixels.
fn simpler(outline: &[[f32; 2]], most: f32) -> Vec<[f32; 2]> {
    let away = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let far = (0..outline.len())
        .max_by(|a, b| away(outline[*a], outline[0]).total_cmp(&away(outline[*b], outline[0])))
        .unwrap();
    let mut closed = outline.to_vec();
    closed.push(outline[0]);
    let mut keep = vec![false; closed.len()];
    (keep[0], keep[far]) = (true, true);
    let mut open = vec![(0, far), (far, closed.len() - 1)];
    while let Some((from, to)) = open.pop() {
        let (a, b) = (closed[from], closed[to]);
        let long = away(a, b).max(1e-6);
        let off = |p: [f32; 2]| {
            ((b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0])).abs() / long
        };
        let Some(worst) = (from + 1..to).max_by(|i, k| off(closed[*i]).total_cmp(&off(closed[*k])))
        else {
            continue;
        };
        if off(closed[worst]) > most {
            keep[worst] = true;
            open.extend([(from, worst), (worst, to)]);
        }
    }
    let points = closed.iter().zip(&keep).filter(|(_, keep)| **keep);
    points.map(|(point, _)| *point).collect()
}

/// On top the photo, its main colors as flat shapes, and only its light and dark. Below them close-ups and
/// the main colors, each as wide as it is common.
fn sheet(photo: &RgbImage, colors: &[[u8; 3]], places: &[usize], width: u32) -> image::RgbaImage {
    const HIGH: u32 = 540;
    const GAP: u32 = 16;
    let flat = RgbImage::from_fn(width, TRACED, |x, y| {
        image::Rgb(colors[places[(y * width + x) as usize]])
    });
    let mut light = imageops::blur(photo, 2.0);
    for pixel in light.pixels_mut() {
        // Five steps, as in a painter's sketch.
        let step = (seen(pixel.0)[0] * 5.0).floor().min(4.0) / 4.0;
        pixel.0 = [(step * 255.0) as u8; 3];
    }
    let wide = (photo.width() * HIGH / photo.height()).max(1);
    let size = [(3 * wide).max(3 * HIGH) + 2 * GAP, 2 * HIGH + 2 * GAP + 80];
    let mut sheet = image::RgbaImage::from_pixel(size[0], size[1], image::Rgba([90, 90, 90, 255]));
    let mut put = |picture: &RgbImage, [w, h]: [u32; 2], x: u32, y: u32| {
        let picture = imageops::resize(picture, w, h, imageops::FilterType::CatmullRom);
        let picture = DynamicImage::ImageRgb8(picture).to_rgba8();
        imageops::replace(&mut sheet, &picture, x.into(), y.into());
    };
    for (i, picture) in [photo, &flat, &light].into_iter().enumerate() {
        put(picture, [wide, HIGH], i as u32 * (wide + GAP), 0);
    }
    let side = (photo.width().min(photo.height()) / 4).max(6);
    let whole = DynamicImage::ImageRgb8(photo.clone()).to_rgba8();
    for (i, [x, y]) in busiest(&whole, side).into_iter().enumerate() {
        let part = imageops::crop_imm(photo, x, y, side, side).to_image();
        put(&part, [HIGH, HIGH], i as u32 * (HIGH + GAP), HIGH + GAP);
    }
    let mut x = 0;
    for (n, color) in colors.iter().enumerate() {
        let part = places.iter().filter(|at| **at == n).count() as f32 / places.len() as f32;
        let wide = ((part * size[0] as f32) as u32).clamp(1, size[0] - x);
        let one = RgbImage::from_pixel(1, 1, image::Rgb(*color));
        put(&one, [wide, 80], x, 2 * (HIGH + GAP));
        x = (x + wide).min(size[0] - 1);
    }
    sheet
}
