//! How much of a pattern flashes. Fast flashes over a large part of the picture can cause seizures.

/// The picture is looked at in this many places.
const PLACES: [u32; 2] = [64, 36];

/// How bright a picture is in 64 x 36 places, 0 to 1 as light and not as numbers in a file.
pub fn brightness(rgba: &[u8], [width, height]: [u32; 2]) -> Vec<f64> {
    let light: Vec<f64> = (0..256)
        .map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect();
    let [across, down] = PLACES;
    let mut sums = vec![(0.0, 0.0); (across * down) as usize];
    let step = (height / 360).max(1) as usize;
    for y in (0..height).step_by(step) {
        for x in (0..width).step_by(step) {
            let i = ((y * width + x) * 4) as usize;
            let [r, g, b] = [0, 1, 2].map(|c| light[rgba[i + c] as usize]);
            let sum = &mut sums[(y * down / height * across + x * across / width) as usize];
            sum.0 += 0.2126 * r + 0.7152 * g + 0.0722 * b;
            sum.1 += 1.0;
        }
    }
    sums.iter().map(|(sum, count)| sum / count).collect()
}

pub fn average(places: &[f64]) -> f64 {
    places.iter().sum::<f64>() / places.len() as f64
}

/// What [`measure`] found, in parts of 100.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Flashes {
    /// How much of the picture flashes more than 3 times in a second. The limit is 25.
    pub often: f64,
    /// How much of it flashes at all.
    pub once: f64,
    /// The most that the whole picture changes in one frame, in parts of full white.
    pub jump: f64,
}

/// Goes by the web guidelines: more than 3 pairs of a rise and a fall of a tenth of full white or more
/// in one second, over more than a quarter of the picture. `frames` are 60 a second, as [`brightness`]
/// gives them.
pub fn measure(frames: &[Vec<f64>]) -> Flashes {
    let places = frames.first().map_or(0, Vec::len);
    let turns: Vec<Vec<usize>> = (0..places)
        .map(|p| {
            let (mut low, mut high, mut up) = (frames[0][p], frames[0][p], None);
            let mut turns = Vec::new();
            for (n, frame) in frames.iter().enumerate() {
                let now = frame[p];
                low = now.min(low);
                high = now.max(high);
                if now - low >= 0.1 && up != Some(true) {
                    (up, high) = (Some(true), now);
                    turns.push(n);
                } else if high - now >= 0.1 && up != Some(false) {
                    (up, low) = (Some(false), now);
                    turns.push(n);
                }
                // From here on only the way back counts.
                match up {
                    Some(true) => low = now.max(low),
                    Some(false) => high = now.min(high),
                    None => {}
                }
            }
            turns
        })
        .collect();
    let within = |from: usize, least: usize| {
        let count = |t: &&Vec<usize>| t.iter().filter(|n| (from..from + 60).contains(n)).count();
        turns.iter().filter(|t| count(t) >= least).count() as f64 * 100.0 / places.max(1) as f64
    };
    let worst = |least| {
        (0..frames.len())
            .map(|from| within(from, least))
            .fold(0.0, f64::max)
    };
    let jump = (frames.windows(2))
        .map(|w| (average(&w[1]) - average(&w[0])).abs())
        .fold(0.0, f64::max);
    Flashes {
        often: worst(7),
        once: worst(2),
        jump: jump * 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_fast_and_large_flashes_count_as_too_many() {
        // `per_sec` flashes in a second, in the first `share` of all places.
        let clip = |per_sec: usize, share: f64| -> Vec<Vec<f64>> {
            let places = (PLACES[0] * PLACES[1]) as usize;
            (0..180)
                .map(|n| {
                    let on = (n * per_sec * 2 / 60) % 2 == 1;
                    let lit = (places as f64 * share) as usize;
                    (0..places)
                        .map(|p| if on && p < lit { 0.8 } else { 0.0 })
                        .collect()
                })
                .collect()
        };
        assert!((measure(&clip(6, 0.5)).often - 50.0).abs() < 0.1);
        let slow = measure(&clip(2, 1.0));
        assert_eq!((slow.often, slow.once), (0.0, 100.0));
        assert_eq!(measure(&clip(6, 0.0)).once, 0.0);
    }
}
