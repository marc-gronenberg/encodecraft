//! The hardware encoder, where there is one. A machine without it, such as most build servers, says so and passes.
#![allow(clippy::unwrap_used)]

use encodecraft_platform::{Codec, Config, HardwareEncoder, Rate};

#[test]
fn pictures_come_out_in_order_with_their_header() {
    for codec in [Codec::H264, Codec::Hevc] {
        let (width, height) = (640u32, 360u32);
        let rate = Rate::Average { kbps: 2000, max_kbps: 4000 };
        let config = Config { codec, width, height, timescale: 30_000, frame_duration: 1001, keyframe_interval: 15, rate };
        let mut encoder = match HardwareEncoder::new(config) {
            Ok(encoder) => encoder,
            Err(why) => {
                eprintln!("skipped {codec:?}: {why}");
                continue;
            }
        };
        assert!(encoder.uses_hardware());
        let grey = vec![128u8; (width * height / 4) as usize];
        let mut packets = Vec::new();
        for number in 0..40u64 {
            let y: Vec<u8> = (0..width * height).map(|i| 16 + ((u64::from(i % width) + number * 4) % 200) as u8).collect();
            packets.extend(encoder.encode(number, &y, &grey, &grey).unwrap());
            assert!(!packets.is_empty() && encoder.parameter_sets().is_some(), "the first picture brings the header");
        }
        packets.extend(encoder.flush().unwrap());
        assert_eq!(packets.iter().map(|p| p.number).collect::<Vec<_>>(), (0..40).collect::<Vec<_>>());
        assert!(packets[0].key && packets.iter().filter(|p| p.key).count() >= 3);
        assert_eq!(encoder.parameter_sets().unwrap().hvcc.is_some(), codec == Codec::Hevc);
    }
}
