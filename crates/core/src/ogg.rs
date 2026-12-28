//! Opus and Vorbis files.

use crate::sound::Sound;
use crate::{Error, OutputFormat, Result, Settings};
use craft_audio::vorbis::encoder as vorbis;
use craft_audio::{CodecId, EncodeOptions, EncodedPacket, PacketEncoder};
use craft_media::ogg::{PageWriter, opus_tags, vorbis_comment};
use std::fs::File;
use std::io::Write;

const VENDOR: &str = concat!("EncodeCraft ", env!("CARGO_PKG_VERSION"));
/// Tells the streams of one file apart; a file here has one.
const SERIAL: u32 = 1;

enum Codec {
    Opus(Box<PacketEncoder>),
    Vorbis { encoder: Box<vorbis::Encoder>, first: bool },
}

pub(crate) struct Writer {
    file: File,
    pages: PageWriter,
    codec: Codec,
}

fn encode_error(e: impl std::fmt::Display) -> Error {
    Error::Encode(e.to_string())
}

impl Writer {
    pub fn new(mut file: File, settings: &Settings, options: &EncodeOptions, sound: &Sound) -> Result<Writer> {
        let (rate, channels) = (sound.sample_rate, sound.layout.channels());
        let mut pages = PageWriter::new(SERIAL);
        let codec = if settings.format == OutputFormat::Opus {
            let encoder = PacketEncoder::new(CodecId::Opus, options, rate, channels)?;
            file.write_all(&pages.header(&encoder.extradata()))?;
            file.write_all(&pages.header(&opus_tags(VENDOR, &[])))?;
            Codec::Opus(Box::new(encoder))
        } else {
            let quality = craft_audio::quality_for_bitrate(settings.audio_kbps, usize::from(channels));
            let encoder = vorbis::Encoder::new(vorbis::EncoderConfig::new(rate, usize::from(channels), quality)).map_err(encode_error)?;
            file.write_all(&pages.header(&encoder.identification()))?;
            file.write_all(&pages.header(&vorbis_comment(VENDOR, &[])))?;
            file.write_all(&pages.header(&encoder.setup()))?;
            Codec::Vorbis { encoder: Box::new(encoder), first: true }
        };
        Ok(Writer { file, pages, codec })
    }

    pub fn write(&mut self, block: &[Vec<f32>], frames: usize) -> Result<()> {
        match &mut self.codec {
            Codec::Opus(encoder) => {
                let packets = encoder.encode(block, frames)?;
                self.add_opus(&packets)
            }
            Codec::Vorbis { encoder, .. } => {
                let planar: Vec<&[f32]> = block.iter().map(|channel| &channel[..frames]).collect();
                let packets = encoder.encode(&planar).map_err(encode_error)?;
                self.add_vorbis(&packets)
            }
        }
    }

    fn add_opus(&mut self, packets: &[EncodedPacket]) -> Result<()> {
        for p in packets {
            self.file.write_all(&self.pages.packet(&p.data, p.pts as i64 + i64::from(p.duration)))?;
        }
        Ok(())
    }

    fn add_vorbis(&mut self, packets: &[(Vec<u8>, i64)]) -> Result<()> {
        for (data, granule) in packets {
            self.file.write_all(&self.pages.packet(data, *granule))?;
            // The first packet gives no sound. On a page of its own it keeps the end of a short file unambiguous.
            if let Codec::Vorbis { first, .. } = &mut self.codec
                && std::mem::take(first)
            {
                self.file.write_all(&self.pages.flush())?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        let end = match &mut self.codec {
            Codec::Opus(encoder) => {
                let packets = encoder.finish()?;
                // The end of the sound itself, so that players drop the encoder's padding.
                let end = encoder.frames() as i64 + i64::from(encoder.priming());
                self.add_opus(&packets)?;
                Some(end)
            }
            Codec::Vorbis { encoder, .. } => {
                let packets = encoder.finish().map_err(encode_error)?;
                self.add_vorbis(&packets)?;
                None
            }
        };
        self.file.write_all(&self.pages.finish(end))?;
        Ok(())
    }
}
