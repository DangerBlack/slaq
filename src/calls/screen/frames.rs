//! Reassembling a video stream's RTP packets into whole frames: the first
//! of the two steps of receiving a shared screen (see `screen.rs`). Kept in a
//! file of its own, free of codecs and of the rest of the crate, so the fuzz
//! target (`fuzz/fuzz_targets/frames.rs`) can compile it alone.

/// The largest encoded frame we reassemble. A 4K keyframe is a few hundred
/// KiB; anything past this is not a picture but a stream that never sends its
/// end-of-frame marker, which would otherwise grow the buffer without bound
/// (#22).
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

/// Reassembles the RTP packets of a video stream into whole frames.
///
/// A frame travels in several packets and ends with the marker bit. A packet
/// lost in the middle makes the frame unusable, and a half frame handed to
/// the decoder does not only come out wrong — it corrupts what follows,
/// because the frames after it are encoded as differences from this one. So a
/// gap in the sequence numbers throws away what has been collected and waits
/// for the next frame.
#[derive(Default)]
pub struct Frames {
    buf: Vec<u8>,
    /// The sequence number of the last packet taken, to see the gaps.
    last_seq: Option<u16>,
    /// A frame already lost: we keep dropping until the next one starts.
    broken: bool,
}

impl Frames {
    /// Adds a packet. Returns the frame when it is complete.
    pub fn push(&mut self, seq: u16, marker: bool, payload: &[u8]) -> Option<Vec<u8>> {
        // Sequence numbers wrap around at 16 bits: the difference has to be
        // computed in that arithmetic, or every wrap would look like an
        // enormous gap.
        if let Some(prev) = self.last_seq {
            if seq.wrapping_sub(prev) != 1 {
                self.broken = true;
                self.buf.clear();
            }
        }
        self.last_seq = Some(seq);

        if self.broken {
            // The end of the broken frame: from the next packet we can start
            // again.
            if marker {
                self.broken = false;
                self.buf.clear();
            }
            return None;
        }

        if self.buf.len().saturating_add(payload.len()) > MAX_FRAME_BYTES {
            // Too big to be a frame: drop it like a lost one and resync on the
            // next marker.
            self.broken = !marker;
            self.buf.clear();
            return None;
        }
        self.buf.extend_from_slice(payload);
        if !marker {
            return None;
        }
        let frame = std::mem::take(&mut self.buf);
        if frame.is_empty() { None } else { Some(frame) }
    }

    /// Whether we are waiting for a frame after losing something.
    #[cfg(test)]
    pub fn recovering(&self) -> bool {
        self.broken
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.last_seq = None;
        self.broken = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_frame_without_an_end_cannot_grow_without_bound() {
        let mut f = Frames::default();
        let chunk = vec![0u8; 64 * 1024];
        let mut seq: u16 = 0;
        // Far more than the cap, never a marker.
        for _ in 0..(MAX_FRAME_BYTES / chunk.len() + 10) {
            assert_eq!(f.push(seq, false, &chunk), None);
            assert!(f.buf.len() <= MAX_FRAME_BYTES);
            seq = seq.wrapping_add(1);
        }
        // The oversized frame is dropped; the next whole one comes through.
        assert_eq!(f.push(seq, true, b"x"), None);
        seq = seq.wrapping_add(1);
        assert_eq!(f.push(seq, true, b"ok"), Some(b"ok".to_vec()));
    }
}
