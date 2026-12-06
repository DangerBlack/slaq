//! H.264 decoding, with Cisco's OpenH264 compiled in.
//!
//! Slack's own clients share in AV1 (or VP8), but an iPad, or Safari, shares
//! in H.264: it is what their hardware encodes. We declare H.264 in the SDP,
//! so without this the share arrived and was silently dropped.
//!
//! OpenH264 is built from source (BSD-2), like libvpx, so the binary stays
//! self-contained. Loading Cisco's prebuilt library at runtime instead (the
//! crate's `libloading` feature) is a loader change only, should it be needed.

use anyhow::{Context as _, Result};
use openh264::decoder::Decoder;
use openh264::formats::YUVSource as _;

use super::Picture;

pub struct H264Decoder {
    inner: Decoder,
}

impl H264Decoder {
    pub fn new() -> Result<Self> {
        let inner = Decoder::new().context("OpenH264 decoder not created")?;
        Ok(Self { inner })
    }

    /// Decodes one access unit (Annex-B NAL units, start codes included) into
    /// a picture.
    ///
    /// Parameter sets (SPS/PPS) on their own produce no picture, and the
    /// decoder may hold a frame back: `None` is an ordinary outcome.
    pub fn decode(&mut self, frame: &[u8]) -> Result<Option<Picture>> {
        let Some(yuv) = self
            .inner
            .decode(frame)
            .context("H.264 frame not decoded")?
        else {
            return Ok(None);
        };
        let (width, height) = yuv.dimensions();
        if width == 0 || height == 0 {
            return Ok(None);
        }
        let mut rgba = vec![0u8; width * height * 4];
        yuv.write_rgba8(&mut rgba);
        Ok(Some(Picture {
            width: width as u32,
            height: height as u32,
            rgba,
        }))
    }
}
