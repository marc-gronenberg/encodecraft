use serde::{Deserialize, Serialize};
use std::fmt;

/// Frames per second as an exact fraction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "(u32, u32)", into = "(u32, u32)")]
pub struct FrameRate {
    num: u32,
    den: u32,
}

const STANDARD: [(u32, u32); 12] =
    [(12, 1), (15, 1), (24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (48, 1), (50, 1), (60000, 1001), (60, 1), (120, 1)];

impl FrameRate {
    pub const PAL: FrameRate = FrameRate { num: 25, den: 1 };

    /// `None` outside 1 to 240 frames per second.
    pub fn new(num: u32, den: u32) -> Option<Self> {
        let rate = f64::from(num) / f64::from(den);
        (den > 0 && (1.0..=240.0).contains(&rate)).then_some(FrameRate { num, den })
    }

    pub fn num(self) -> u32 {
        self.num
    }

    pub fn den(self) -> u32 {
        self.den
    }

    pub fn as_f64(self) -> f64 {
        f64::from(self.num) / f64::from(self.den)
    }

    /// The nearest standard rate when one is as close as container timestamps can tell, else the
    /// rate to a thousandth.
    fn near(rate: f64) -> Option<Self> {
        let (num, den) = STANDARD
            .into_iter()
            .map(|(n, d)| ((f64::from(n) / f64::from(d) / rate - 1.0).abs(), (n, d)))
            .filter(|(off, _)| *off < 0.004)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map_or(((rate * 1000.0).round() as u32, 1000), |(_, r)| r);
        Self::new(num, den)
    }

    /// The rate of frames shown at `times` (seconds, ascending). A recording whose frames are not
    /// evenly spaced gets the rate of its typical gap, so its fastest parts keep their frames.
    pub(crate) fn of_times(times: &[f64]) -> Option<Self> {
        let (first, last) = (*times.first()?, *times.last()?);
        let mut gaps: Vec<f64> = times.windows(2).map(|w| w[1] - w[0]).filter(|g| *g > 0.0).collect();
        if gaps.is_empty() {
            return None;
        }
        let average = (last - first) / gaps.len() as f64;
        let mid = gaps.len() / 2;
        let median = *gaps.select_nth_unstable_by(mid, f64::total_cmp).1;
        // The average is the finer measure: single gaps are rounded to the container's clock.
        let gap = if (median / average - 1.0).abs() < 0.05 { average } else { median };
        Self::near((1.0 / gap).clamp(1.0, 120.0))
    }
}

impl TryFrom<(u32, u32)> for FrameRate {
    type Error = &'static str;
    fn try_from((num, den): (u32, u32)) -> Result<Self, Self::Error> {
        Self::new(num, den).ok_or("frame rate out of range")
    }
}

impl From<FrameRate> for (u32, u32) {
    fn from(r: FrameRate) -> Self {
        (r.num, r.den)
    }
}

impl fmt::Display for FrameRate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = format!("{:.3}", self.as_f64());
        f.write_str(text.trim_end_matches('0').trim_end_matches('.'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn times(rate: f64, clock: f64, n: u32) -> Vec<f64> {
        (0..n).map(|i| (f64::from(i) / rate * clock).round() / clock).collect()
    }

    #[test]
    fn ntsc_and_whole_rates_stay_apart_on_a_millisecond_clock() {
        assert_eq!(FrameRate::of_times(&times(24000.0 / 1001.0, 1000.0, 300)), FrameRate::new(24000, 1001));
        assert_eq!(FrameRate::of_times(&times(24.0, 1000.0, 300)), FrameRate::new(24, 1));
        assert_eq!(FrameRate::of_times(&times(60000.0 / 1001.0, 1000.0, 300)), FrameRate::new(60000, 1001));
    }

    #[test]
    fn a_pause_does_not_lower_the_rate() {
        let mut t = times(30.0, 90_000.0, 60);
        t.push(20.0);
        assert_eq!(FrameRate::of_times(&t), FrameRate::new(30, 1));
    }
}
