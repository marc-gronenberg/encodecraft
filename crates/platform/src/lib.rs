//! What EncodeCraft uses of the operating system itself: the hardware video encoder of a Mac.
//!
//! Elsewhere [`HardwareEncoder::new`] says that there is none, and callers use the built-in encoders.

#[cfg(target_os = "macos")]
mod videotoolbox;
#[cfg(target_os = "macos")]
pub use videotoolbox::HardwareEncoder;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Codec {
    H264,
    Hevc,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Rate {
    /// From 0 to 1, the best.
    Quality(f64),
    /// An average bit rate with a ceiling over each second.
    Average { kbps: u32, max_kbps: u32 },
}

/// What to encode: 8-bit 4:2:0 pictures, BT.709, limited range.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub codec: Codec,
    /// Even, like the height.
    pub width: u32,
    pub height: u32,
    /// The numerator of the frame rate.
    pub timescale: u32,
    /// The denominator of the frame rate.
    pub frame_duration: u32,
    /// Pictures from one key picture to the next.
    pub keyframe_interval: u32,
    pub rate: Rate,
}

/// One coded picture; they come in the order they are shown in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packet {
    /// NAL units, each after its length in 4 bytes.
    pub data: Vec<u8>,
    pub key: bool,
    /// The number the picture was encoded under.
    pub number: i64,
}

/// What a file's header states about the stream: NAL units without a length.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParameterSets {
    /// HEVC only.
    pub vps: Vec<Vec<u8>>,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
    /// HEVC only: the `hvcC` record.
    pub hvcc: Option<Vec<u8>>,
}

/// The encoder of a system without one.
#[cfg(not(target_os = "macos"))]
pub struct HardwareEncoder(std::convert::Infallible);

#[cfg(not(target_os = "macos"))]
impl HardwareEncoder {
    pub fn new(_: Config) -> Result<Self, String> {
        Err("hardware encoding is only built for macOS".into())
    }

    pub fn uses_hardware(&self) -> bool {
        match self.0 {}
    }

    pub fn parameter_sets(&self) -> Option<ParameterSets> {
        match self.0 {}
    }

    pub fn encode(&mut self, _: u64, _: &[u8], _: &[u8], _: &[u8]) -> Result<Vec<Packet>, String> {
        match self.0 {}
    }

    pub fn flush(&mut self) -> Result<Vec<Packet>, String> {
        match self.0 {}
    }
}
