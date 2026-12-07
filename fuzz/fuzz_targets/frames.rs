#![no_main]
use libfuzzer_sys::fuzz_target;

// Screen-share RTP reassembly (`Frames`), compiled straight from the app's
// source. Built without the `video`/`vp8` features, so the decoders are not
// part of it: they are C libraries fuzzed upstream (see threat model, T7).
#[allow(dead_code)]
#[path = "../../src/calls/screen/frames.rs"]
mod screen;

// Input: a sequence of packets, each `[seq: u16 LE][marker: u8][len: u16 LE]`
// followed by `len` bytes of payload.
fuzz_target!(|data: &[u8]| {
    let mut frames = screen::Frames::default();
    let mut rest = data;
    while rest.len() >= 5 {
        let seq = u16::from_le_bytes([rest[0], rest[1]]);
        let marker = rest[2] & 1 == 1;
        let len = u16::from_le_bytes([rest[3], rest[4]]) as usize;
        rest = &rest[5..];
        let take = len.min(rest.len());
        let (payload, tail) = rest.split_at(take);
        rest = tail;
        if let Some(frame) = frames.push(seq, marker, payload) {
            assert!(!frame.is_empty());
            assert!(frame.len() <= screen::MAX_FRAME_BYTES);
        }
    }
});
