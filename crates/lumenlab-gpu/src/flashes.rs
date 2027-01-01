//! How much of a pattern flashes. Fast flashes over a large part of the picture can cause seizures.

/// The picture is looked at in this many places.
const PLACES: [u32; 2] = [64, 36];

/// How much light each number in a picture stands for, 0 to 1.
fn light_of_numbers() -> Vec<f64> {
    (0..256)
        .map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        })
        .collect()
}

/// How bright a picture is in 64 x 36 places, 0 to 1 as light and not as numbers in a file.
pub fn brightness(rgba: &[u8], [width, height]: [u32; 2]) -> Vec<f64> {
    let light = light_of_numbers();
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

/// The same in squares of `side` pixels, and from every pixel. Thin lines that move need this, as in
/// the few places of [`brightness`] every line that passes looks like a flash.
pub fn brightness_in_squares(rgba: &[u8], [width, _]: [u32; 2], side: u32) -> Vec<f64> {
    let light = light_of_numbers();
    let [red, green, blue] =
        [0.2126, 0.7152, 0.0722].map(|part| light.iter().map(|v| v * part).collect::<Vec<f64>>());
    let (wide, side) = (width as usize, side as usize);
    // What is left over at the right and at the bottom is not looked at.
    rgba.chunks_exact(wide * 4 * side)
        .flat_map(|rows| {
            let mut sums = vec![0.0; wide / side];
            for row in rows.chunks_exact(wide * 4) {
                for (sum, pixels) in sums.iter_mut().zip(row.chunks_exact(side * 4)) {
                    for p in pixels.as_chunks::<4>().0 {
                        *sum += red[p[0] as usize] + green[p[1] as usize] + blue[p[2] as usize];
                    }
                }
            }
            sums.into_iter().map(move |sum| sum / (side * side) as f64)
        })
        .collect()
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

/// More than 3 pairs of a rise and a fall.
const MANY: usize = 7;

/// What one place did so far.
#[derive(Debug, Clone, Copy)]
struct Place {
    low: f64,
    high: f64,
    /// Whether it got brighter the last time. None before the first time.
    up: Option<bool>,
    /// The frames of the last turns, going round.
    turns: [usize; MANY],
    count: usize,
}

impl Place {
    fn look(&mut self, frame: usize, now: f64) {
        self.low = now.min(self.low);
        self.high = now.max(self.high);
        let up = if now - self.low >= 0.1 && self.up != Some(true) {
            true
        } else if self.high - now >= 0.1 && self.up != Some(false) {
            false
        } else {
            // From here on only the way back counts.
            match self.up {
                Some(true) => self.low = now,
                Some(false) => self.high = now,
                None => {}
            }
            return;
        };
        self.up = Some(up);
        (self.low, self.high) = (now, now);
        self.turns[self.count % MANY] = frame;
        self.count += 1;
    }

    /// Whether the last `least` turns were all in the second that ends with this frame.
    fn turned(&self, frame: usize, least: usize) -> bool {
        self.count >= least && frame - self.turns[(self.count - least) % MANY] < 60
    }
}

/// Counts flashes picture by picture, so that a long clip does not have to fit in memory.
///
/// Goes by the web guidelines: more than 3 pairs of a rise and a fall of a tenth of full white or more
/// in one second, over more than a quarter of the picture.
#[derive(Debug, Clone, Default)]
pub struct FlashCounter {
    places: Vec<Place>,
    frame: usize,
    /// The most places at any time.
    often: usize,
    once: usize,
    before: f64,
    jump: f64,
}

impl FlashCounter {
    /// The next picture, 60 a second, always with as many places.
    pub fn look(&mut self, places: &[f64]) {
        let now = average(places);
        if self.places.is_empty() {
            self.before = now;
            let place = |v: &f64| Place {
                low: *v,
                high: *v,
                up: None,
                turns: [0; MANY],
                count: 0,
            };
            self.places = places.iter().map(place).collect();
        }
        let (mut often, mut once) = (0, 0);
        for (place, now) in self.places.iter_mut().zip(places) {
            place.look(self.frame, *now);
            often += usize::from(place.turned(self.frame, MANY));
            once += usize::from(place.turned(self.frame, 2));
        }
        self.often = self.often.max(often);
        self.once = self.once.max(once);
        self.jump = self.jump.max((now - self.before).abs());
        self.before = now;
        self.frame += 1;
    }

    pub fn found(&self) -> Flashes {
        let share = |count: usize| count as f64 * 100.0 / self.places.len().max(1) as f64;
        Flashes {
            often: share(self.often),
            once: share(self.once),
            jump: self.jump * 100.0,
        }
    }
}

/// Counts the flashes of a whole clip. `frames` are 60 a second, as [`brightness`] gives them.
pub fn measure(frames: &[Vec<f64>]) -> Flashes {
    let mut counter = FlashCounter::default();
    for frame in frames {
        counter.look(frame);
    }
    counter.found()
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

    #[test]
    fn squares_are_averages_of_all_their_pixels() {
        // 5 x 4 pixels: white on the left, the rest black, and a column that is left over.
        let picture: Vec<u8> = (0..20)
            .flat_map(|i| [if i % 5 < 1 { 255 } else { 0 }; 4])
            .collect();
        let squares = brightness_in_squares(&picture, [5, 4], 2);
        assert_eq!(squares.len(), 4);
        for (found, wanted) in squares.iter().zip([0.5, 0.0, 0.5, 0.0]) {
            assert!((found - wanted).abs() < 1e-9, "{squares:?}");
        }
    }
}
