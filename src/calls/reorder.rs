//! Puts received video packets back in sequence order before they are
//! reassembled into frames.
//!
//! The receiver asks for lost packets again (RTCP NACK, from webrtc-rs's
//! default interceptors). A retransmitted packet arrives late, after packets
//! that followed it. The frame reassemblers only accept a contiguous run of
//! sequence numbers: without this stage every retransmission arrived too late
//! to help, the frame it belonged to was dropped anyway, and the gap it left
//! was also counted as loss.
//!
//! A hole is waited for briefly ([`WAIT`]); past that, or when too much is
//! held, it is given up and the packets after it go on, so the reassembler sees
//! the jump in sequence numbers and drops the damaged frame as before.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// How long a missing packet is waited for. A retransmission takes about a
/// round trip; past this the frame is late anyway.
pub const WAIT: Duration = Duration::from_millis(150);
/// The most packets held while waiting (a 30 fps screen at a few Mbps is a
/// few hundred packets a second).
const MAX_HELD: usize = 512;

/// One packet handed on in order.
#[derive(Debug, PartialEq, Eq)]
pub struct Packet {
    pub seq: u16,
    pub marker: bool,
    pub payload: Vec<u8>,
}

#[derive(Default)]
pub struct Reorder {
    /// The extended (wrap-free) sequence number expected next.
    next: Option<u64>,
    /// The last extended number seen, to unwrap the next 16-bit one.
    last: Option<u64>,
    held: BTreeMap<u64, (Instant, bool, Vec<u8>)>,
    /// Sequence numbers given up as lost since the last [`Self::take_lost`].
    lost: u64,
}

impl Reorder {
    /// The 16-bit sequence number as a position in an endless count,
    /// taking the nearest one to the last seen (so a wrap is not a jump).
    fn extend(&mut self, seq: u16) -> u64 {
        let ext = match self.last {
            None => (1u64 << 32) + seq as u64,
            Some(last) => {
                let delta = seq.wrapping_sub(last as u16) as i16 as i64;
                (last as i64 + delta) as u64
            }
        };
        if self.last.is_none_or(|l| ext > l) {
            self.last = Some(ext);
        }
        ext
    }

    /// Takes one received packet; returns those now ready, in order.
    pub fn push(&mut self, seq: u16, marker: bool, payload: &[u8], now: Instant) -> Vec<Packet> {
        let ext = self.extend(seq);
        let next = *self.next.get_or_insert(ext);
        if ext < next {
            // Already handed on, or given up on: a duplicate or too late.
            return Vec::new();
        }
        self.held
            .entry(ext)
            .or_insert_with(|| (now, marker, payload.to_vec()));
        self.drain(now)
    }

    /// Packets given up as lost since the last call.
    pub fn take_lost(&mut self) -> u64 {
        std::mem::take(&mut self.lost)
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn drain(&mut self, now: Instant) -> Vec<Packet> {
        let mut out = Vec::new();
        loop {
            let Some(next) = self.next else { break };
            if let Some((_, marker, payload)) = self.held.remove(&next) {
                out.push(Packet {
                    seq: next as u16,
                    marker,
                    payload,
                });
                self.next = Some(next + 1);
                continue;
            }
            // A hole at `next`. Wait for it, unless the oldest packet behind
            // it has waited long enough or too much is held.
            let Some((&first, &(since, _, _))) = self.held.iter().next() else {
                break;
            };
            let waited = self
                .held
                .values()
                .map(|(t, _, _)| *t)
                .min()
                .unwrap_or(since);
            if now.duration_since(waited) < WAIT && self.held.len() < MAX_HELD {
                break;
            }
            self.lost += first - next;
            self.next = Some(first);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seqs(v: &[Packet]) -> Vec<u16> {
        v.iter().map(|p| p.seq).collect()
    }

    #[test]
    fn in_order_packets_pass_straight_through() {
        let mut r = Reorder::default();
        let t = Instant::now();
        for s in 10..15u16 {
            assert_eq!(seqs(&r.push(s, s == 14, b"x", t)), vec![s]);
        }
        assert_eq!(r.take_lost(), 0);
    }

    /// The case that broke the screen: a packet is lost, the next ones arrive,
    /// then its retransmission. Everything comes out in order, nothing lost.
    #[test]
    fn a_late_retransmission_fills_its_hole() {
        let mut r = Reorder::default();
        let t = Instant::now();
        assert_eq!(seqs(&r.push(1, false, b"a", t)), vec![1]);
        assert!(r.push(3, false, b"c", t).is_empty());
        assert!(r.push(4, true, b"d", t).is_empty());
        let out = r.push(2, false, b"b", t + Duration::from_millis(60));
        assert_eq!(seqs(&out), vec![2, 3, 4]);
        assert!(out[2].marker);
        assert_eq!(r.take_lost(), 0);
    }

    #[test]
    fn a_hole_is_given_up_after_the_wait() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(1, false, b"a", t);
        assert!(r.push(3, false, b"c", t).is_empty());
        let out = r.push(4, true, b"d", t + WAIT);
        assert_eq!(
            seqs(&out),
            vec![3, 4],
            "2 is skipped, the jump stays visible"
        );
        assert_eq!(r.take_lost(), 1);
        // The retransmission arriving after that is dropped, not replayed.
        assert!(r.push(2, false, b"b", t + WAIT * 2).is_empty());
    }

    /// End to end with the AV1 reassembler: a frame in three packets whose
    /// middle one arrives last, as a retransmission. Straight into the
    /// reassembler the frame is lost; through the reorder stage it is whole.
    #[test]
    fn an_av1_frame_survives_a_retransmission() {
        use crate::calls::screen::av1_rtp::Av1Frames;
        // One OBU (a padding OBU, type 15) split in three: the aggregation
        // header says "one element" (W=1), and Y/Z mark the continuations.
        let first = [0b0101_0000, 0b0111_1000, 1, 2];
        let middle = [0b1101_0000, 3, 4];
        let last = [0b1001_0000, 5, 6];
        let arrival = [
            (1u16, false, &first[..]),
            (3, true, &last[..]),
            (2, false, &middle[..]),
        ];

        let mut direct = Av1Frames::default();
        let units: Vec<_> = arrival
            .iter()
            .filter_map(|(s, m, p)| direct.push(*s, *m, p))
            .collect();
        assert!(units.is_empty(), "out of order, the frame is dropped");

        let mut r = Reorder::default();
        let mut frames = Av1Frames::default();
        let t = Instant::now();
        let units: Vec<_> = arrival
            .iter()
            .flat_map(|(s, m, p)| r.push(*s, *m, p, t))
            .filter_map(|p| frames.push(p.seq, p.marker, &p.payload))
            .collect();
        assert_eq!(units.len(), 1, "back in order, the frame is whole");
    }

    #[test]
    fn duplicates_are_dropped() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(1, false, b"a", t);
        r.push(2, false, b"b", t);
        assert!(r.push(2, false, b"b", t).is_empty());
        assert!(r.push(1, false, b"a", t).is_empty());
    }

    #[test]
    fn the_sequence_number_wraps_without_a_hole() {
        let mut r = Reorder::default();
        let t = Instant::now();
        let mut got = Vec::new();
        for s in [65534u16, 65535, 0, 1] {
            got.extend(seqs(&r.push(s, false, b"x", t)));
        }
        assert_eq!(got, vec![65534, 65535, 0, 1]);
        // Reordered across the wrap too.
        let mut r = Reorder::default();
        r.push(65534, false, b"x", t);
        assert!(r.push(0, false, b"x", t).is_empty());
        assert_eq!(seqs(&r.push(65535, false, b"x", t)), vec![65535, 0]);
    }

    #[test]
    fn holding_too_much_gives_up_the_hole() {
        let mut r = Reorder::default();
        let t = Instant::now();
        r.push(0, false, b"x", t);
        let mut out = Vec::new();
        for s in 2..(2 + MAX_HELD as u16) {
            out.extend(r.push(s, false, b"x", t));
        }
        assert_eq!(out.first().map(|p| p.seq), Some(2));
        assert_eq!(r.take_lost(), 1);
    }
}
