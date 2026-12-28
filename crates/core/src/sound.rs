//! A file's sound at the rate and channels an encoder takes.

use crate::source::Source;
use crate::{Channels, Result};
use craft_audio::{ChannelLayout, Decoder};
use craft_audio_dsp::resample::StreamResampler;

/// The decoder read as a stream of absolute frames; frames before the first are silence.
struct Feed {
    decoder: Decoder<'static>,
    held: Vec<Vec<f32>>,
    /// The source frame `held` starts at.
    start: i64,
    ended: bool,
    failure: Option<crate::Error>,
}

impl Feed {
    fn end(&self) -> i64 {
        self.start + self.held.first().map_or(0, Vec::len) as i64
    }

    fn fill(&mut self, until: i64) {
        while !self.ended && self.end() < until {
            match self.decoder.next_block() {
                Ok(Some(block)) => self.held.iter_mut().zip(&block.channels).for_each(|(h, c)| h.extend_from_slice(c)),
                Ok(None) => self.ended = true,
                Err(e) => {
                    self.failure.get_or_insert(e.into());
                    self.ended = true;
                }
            }
        }
    }

    /// Frames `[from, from + n)`; what the source does not have is silent. Never asked for
    /// anything before `from` again.
    fn pull(&mut self, from: i64, n: usize) -> Vec<Vec<f32>> {
        self.fill(from + n as i64);
        let drop = usize::try_from(from - self.start).unwrap_or(0).min(self.held.first().map_or(0, Vec::len));
        let before = usize::try_from(self.start - from).unwrap_or(0).min(n);
        let out = self
            .held
            .iter_mut()
            .map(|h| {
                h.drain(..drop);
                let mut out = vec![0.0; before];
                out.extend(h.iter().take(n - before));
                out.resize(n, 0.0);
                out
            })
            .collect();
        self.start += drop as i64;
        out
    }
}

pub(crate) struct Sound {
    feed: Feed,
    resampler: Option<StreamResampler>,
    /// Per output channel, the weight of each source channel; `None` keeps the channels.
    mix: Option<Vec<Vec<f32>>>,
    pub sample_rate: u32,
    pub layout: ChannelLayout,
    from: u32,
    position: i64,
}

fn mix_to(layout: &ChannelLayout, channels: usize) -> Vec<Vec<f32>> {
    let speakers = layout.speakers();
    let weights = |left: bool| -> Vec<f32> {
        let own = if left { 'L' } else { 'R' };
        (0..usize::from(layout.channels()))
            .map(|i| match speakers.get(i).map(|s| s.label()) {
                Some("LFE") => 0.0,
                Some("L") => f32::from(left),
                Some("R") => f32::from(!left),
                Some(s) if s.starts_with(['L', 'R']) => {
                    if s.starts_with(own) {
                        std::f32::consts::FRAC_1_SQRT_2
                    } else {
                        0.0
                    }
                }
                Some(_) => std::f32::consts::FRAC_1_SQRT_2,
                None => f32::from((i % 2 == 0) == left),
            })
            .collect()
    };
    let (l, r) = (weights(true), weights(false));
    let rows = if channels == 1 { vec![l.iter().zip(&r).map(|(l, r)| l + r).collect()] } else { vec![l, r] };
    // Full scale in every channel stays within full scale.
    let loudest = rows.iter().map(|row: &Vec<f32>| row.iter().sum::<f32>()).fold(f32::MIN_POSITIVE, f32::max);
    rows.into_iter().map(|row| row.into_iter().map(|w| w / loudest).collect()).collect()
}

impl Sound {
    /// `rates` are the ones the format holds (empty: any), `most` its channel count.
    pub fn open(source: &Source, channels: Channels, rates: &[u32], most: u16) -> Result<Sound> {
        let decoder = source.open_audio()?;
        let info = decoder.info();
        let (from, layout) = (info.sample_rate, info.layout);
        let sample_rate = if rates.is_empty() || rates.contains(&from) {
            from
        } else if from % 11_025 == 0 && rates.contains(&44_100) {
            44_100
        } else {
            48_000
        };
        let wanted = match channels {
            Channels::Mono => 1,
            Channels::Stereo => 2,
            Channels::Source if layout.channels() > most => 2,
            Channels::Source => layout.channels(),
        };
        let mix = (wanted != layout.channels()).then(|| mix_to(&layout, usize::from(wanted)));
        let out_layout = if mix.is_some() { ChannelLayout::default_for(wanted) } else { layout };
        let delay = (source.audio_delay * f64::from(from)).round() as i64;
        Ok(Sound {
            feed: Feed { decoder, held: vec![Vec::new(); usize::from(layout.channels())], start: delay, ended: false, failure: None },
            resampler: (sample_rate != from).then(|| StreamResampler::new(from, sample_rate)),
            mix,
            sample_rate,
            layout: out_layout,
            from,
            position: 0,
        })
    }

    /// Length in seconds as the file states it.
    pub fn seconds(&self) -> f64 {
        self.feed.start as f64 / f64::from(self.from) + self.feed.decoder.info().duration_secs()
    }

    /// The next frames, at most `n`; empty at the end.
    pub fn read(&mut self, n: usize) -> Result<Vec<Vec<f32>>> {
        let mut out = match &mut self.resampler {
            Some(r) => r.process(self.position, n, |from, n| self.feed.pull(from, n)),
            None => self.feed.pull(self.position, n),
        };
        if let Some(e) = self.feed.failure.take() {
            return Err(e);
        }
        // Whether these are the last frames shows only once the source has been asked for more.
        let (from, to) = (i128::from(self.from), i128::from(self.sample_rate));
        let got = out.first().map_or(0, Vec::len);
        self.feed.fill((((i128::from(self.position) + got as i128) * from) / to) as i64 + 1);
        if self.feed.ended {
            let total = (i128::from(self.feed.end()) * to + from - 1).div_euclid(from) as i64;
            let left = usize::try_from(total - self.position).unwrap_or(0);
            out.iter_mut().for_each(|c| c.truncate(left));
        }
        self.position += out.first().map_or(0, Vec::len) as i64;
        let Some(mix) = &self.mix else { return Ok(out) };
        let frames = out.first().map_or(0, Vec::len);
        Ok(mix.iter().map(|row| (0..frames).map(|i| row.iter().zip(&out).map(|(w, c)| w * c[i]).sum()).collect()).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surround_folds_to_stereo_without_clipping_or_swapping_sides() {
        let mix = mix_to(&ChannelLayout::SURROUND_5_1, 2);
        for row in &mix {
            assert!(row.iter().sum::<f32>() <= 1.0001);
        }
        assert!(mix[0][0] > 0.0 && mix[0][1] == 0.0 && mix[1][0] == 0.0 && mix[1][1] > 0.0);
        assert!(mix[0][2] > 0.0 && mix[0][2] == mix[1][2]);
    }

    #[test]
    fn mono_spreads_to_both_sides() {
        assert_eq!(mix_to(&ChannelLayout::MONO, 2), vec![vec![1.0], vec![1.0]]);
    }
}
