use anyhow::Result;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::info;
use webrtc::track::track_local::track_local_static_sample::TrackLocalStaticSample;

#[cfg(feature = "vp8")]
#[cfg(feature = "vp8")]
use std::time::SystemTime;
#[cfg(feature = "vp8")]
use tracing::warn;
#[cfg(feature = "vp8")]
use webrtc::media::Sample;

#[cfg(feature = "vp8")]
use crate::calls::screen::capture::{self, PixelOrder};

/// The screen is captured at this rate, and the send descriptor declares it
/// to the SFU. 30 fps is what the SHM capture pipeline can sustain at 1080p;
/// with the old socket-based capture 15 was already optimistic.
#[cfg(feature = "vp8")]
pub(crate) const SCREEN_SEND_FPS: u32 = 30;
/// The bitrate the send descriptor promises (`maxBitrateKbps`), in bits.
#[cfg(feature = "vp8")]
const SCREEN_SEND_BITRATE_BPS: u32 = 3_000_000;

/// The capture-and-encode loop, shared by screen sharing and content publish.
///
/// It runs on a thread of its own, not on the call's runtime: a call owns a
/// dedicated OS thread and a current-thread runtime that also drives the
/// audio, so capturing and encoding here as ordinary tasks starved the
/// microphone and the far side stopped hearing us as soon as a share started.
/// Only `write_sample` is asynchronous, and it is driven through a handle to
/// the call's runtime.
#[cfg(feature = "vp8")]
pub(crate) fn spawn_capture(
    track: Arc<TrackLocalStaticSample>,
    sharing: Arc<AtomicBool>,
    connected: Arc<AtomicBool>,
    keyframe_wanted: Arc<AtomicBool>,
    display_id: Option<u32>,
    mut stop_rx: tokio::sync::oneshot::Receiver<()>,
) {
    use tokio::sync::oneshot::error::TryRecvError;

    let handle = tokio::runtime::Handle::current();
    std::thread::spawn(move || {
        let mut source = match capture::open(display_id) {
            Ok(source) => source,
            Err(e) => {
                warn!("No screen found for capture: {e:#}");
                sharing.store(false, Ordering::SeqCst);
                return;
            }
        };
        let (src_w, src_h) = source.dimensions();

        info!("Screen sharing started: {src_w}x{src_h}");

        let mut next_tick = std::time::Instant::now();
        let mut encoder: Option<shiguredo_libvpx::Encoder> = None;
        let mut encoder_size = (0u32, 0u32);
        let mut frame_count = 0u64;
        let mut ts: u64 = 0;
        // The first frame has to be a keyframe, or the decoder has nothing to
        // start from.
        let mut force_keyframe = true;
        let mut last_frame_at = std::time::Instant::now();
        let mut last_keyframe_at = std::time::Instant::now();
        // The host may not keep up with 1080p30 — a busy machine, a slow CPU.
        // Rather than send frames late, step down until the work per frame
        // fits the budget, and back up when there is headroom. Frame rate goes
        // first and resolution last: a shared screen is mostly text, which a
        // lower resolution makes unreadable while fewer frames per second
        // barely show (#47).
        const QUALITY: [(u32, u32, u32); 6] = [
            (30, 1920, 1080),
            (15, 1920, 1080),
            (10, 1920, 1080),
            (10, 1600, 900),
            (10, 1280, 720),
            (10, 960, 540),
        ];
        let mut quality = 0usize;
        let mut work_ema_ms = 0.0f64;
        let mut checked_at = 0u64;

        loop {
            if !matches!(stop_rx.try_recv(), Err(TryRecvError::Empty)) {
                info!("Screen capture stopped");
                break;
            }

            if !sharing.load(Ordering::SeqCst) {
                break;
            }

            let (fps, max_w, max_h) = QUALITY[quality];
            let frame_budget_ms = 1000.0 / fps as f64;
            next_tick += std::time::Duration::from_millis(1000 / fps as u64);
            let now = std::time::Instant::now();
            if next_tick > now {
                std::thread::sleep(next_tick - now);
            } else {
                next_tick = now;
            }

            // Writing before the transport is up throws the first keyframe
            // away: `write_sample` returns `Ok` and sends nothing. The far
            // side then has no keyframe to decode from and waits forever, so
            // the frames are not even produced until the connection is ready.
            if !connected.load(Ordering::SeqCst) {
                force_keyframe = true;
                continue;
            }

            // The RTP timestamp advances by the sample's duration, and that must
            // be the real time between frames, not the nominal 1/30 s: when the
            // host cannot keep up and frames come slower, a fixed duration makes
            // the RTP clock fall behind wall-clock time and the receiver's
            // latency grows without bound.
            let frame_at = std::time::Instant::now();
            let frame_dt = frame_at
                .saturating_duration_since(last_frame_at)
                .max(std::time::Duration::from_millis(1));
            last_frame_at = frame_at;

            if let Err(e) = source.capture() {
                warn!("Screen capture failed: {e}");
                continue;
            }

            let (full_w, full_h) = source.dimensions();
            // The capture is the physical resolution — 2x on a HiDPI screen —
            // and software VP8 cannot keep up with 4K: the frame is scaled to
            // fit inside 1080p before encoding. libvpx also wants even
            // dimensions: with an odd one the plane strides and the packed
            // I420 layout disagree and the encoded frame is wrong from the
            // first row on.
            let (w, h) = fit_within(full_w, full_h, max_w, max_h);
            if w == 0 || h == 0 {
                continue;
            }

            let i420 = match convert_to_i420(
                source.bytes(),
                full_w as usize,
                full_h as usize,
                w as usize,
                h as usize,
                source.pixel_order(),
            ) {
                Some(yuv) => yuv,
                None => continue,
            };

            if encoder_size != (w, h) {
                match build_encoder(w, h) {
                    Ok(e) => {
                        info!("VP8 encoder ready: {w}x{h}");
                        encoder = Some(e);
                        encoder_size = (w, h);
                        force_keyframe = true;
                    }
                    Err(e) => {
                        warn!("VP8 encoder not created: {e:#}");
                        sharing.store(false, Ordering::SeqCst);
                        break;
                    }
                }
            }
            let Some(enc) = encoder.as_mut() else {
                continue;
            };

            // A receiver's request, at most twice a second: several viewers
            // joining at once must not turn the share into a keyframe stream.
            if keyframe_wanted.load(Ordering::SeqCst)
                && last_keyframe_at.elapsed() >= std::time::Duration::from_millis(500)
            {
                keyframe_wanted.store(false, Ordering::SeqCst);
                force_keyframe = true;
            }
            if force_keyframe {
                last_keyframe_at = std::time::Instant::now();
            }

            let (y, u, v) = split_planes(&i420, w as usize, h as usize);
            let options = shiguredo_libvpx::EncodeOptions { force_keyframe };
            force_keyframe = false;
            if let Err(e) = enc.encode(&shiguredo_libvpx::ImageData::I420 { y, u, v }, &options) {
                warn!("VP8 frame not encoded: {e}");
                continue;
            }

            // One input frame can yield more than one packet; drain them all,
            // copying each out before the next borrow of the encoder.
            loop {
                let Some(data) = enc.next_frame().map(|f| f.data().to_vec()) else {
                    break;
                };
                let sample = Sample {
                    data: data.into(),
                    duration: frame_dt,
                    timestamp: SystemTime::now(),
                    packet_timestamp: ts as u32,
                    prev_dropped_packets: 0,
                    prev_padding_packets: 0,
                };
                if let Err(e) = handle.block_on(track.write_sample(&sample)) {
                    warn!("Failed to write screen sample: {e}");
                    sharing.store(false, Ordering::SeqCst);
                    return;
                }
            }

            if frame_count == 0 {
                info!("first screen frame sent");
            }
            frame_count += 1;
            ts += 1000 / fps as u64;

            if frame_count % (fps as u64 * 5) == 0 {
                info!("sharing: {frame_count} frames sent");
            }

            // If producing a frame consistently takes well over 1/fps, the
            // resolution is too high for this host; if it is comfortably under,
            // there is room for more detail. Evaluated once a second so the
            // level does not flap.
            let work_ms = frame_at.elapsed().as_secs_f64() * 1000.0;
            work_ema_ms = if work_ema_ms == 0.0 {
                work_ms
            } else {
                work_ema_ms * 0.8 + work_ms * 0.2
            };
            if frame_count - checked_at >= fps as u64 {
                checked_at = frame_count;
                if work_ema_ms > frame_budget_ms * 1.2 && quality + 1 < QUALITY.len() {
                    quality += 1;
                    let (f, w, h) = QUALITY[quality];
                    info!("sharing: stepped down to {w}x{h} at {f} fps (frame {work_ema_ms:.0}ms)");
                } else if quality > 0 {
                    // Step back up only if the work fits the faster level's budget.
                    let up_budget_ms = 1000.0 / QUALITY[quality - 1].0 as f64;
                    if work_ema_ms < up_budget_ms * 0.55 {
                        quality -= 1;
                        let (f, w, h) = QUALITY[quality];
                        info!("sharing: stepped up to {w}x{h} at {f} fps");
                    }
                }
            }
        }
    });
}

/// Builds the VP8 encoder for a screen of the given size.
#[cfg(feature = "vp8")]
fn build_encoder(width: u32, height: u32) -> Result<shiguredo_libvpx::Encoder> {
    shiguredo_libvpx::Encoder::new(encoder_config(width, height))
        .map_err(|e| anyhow::anyhow!("{e}"))
}

/// The VP8 settings for a screen share of the given size.
#[cfg(feature = "vp8")]
fn encoder_config(width: u32, height: u32) -> shiguredo_libvpx::EncoderConfig {
    use shiguredo_libvpx as vpx;
    let mut config = vpx::EncoderConfig::new(
        width as usize,
        height as usize,
        vpx::ImageFormat::I420,
        vpx::CodecConfig::Vp8(vpx::Vp8Config {
            // A keyframe may take at most ~1 s of the bitrate (3000% of one
            // frame's share at 30 fps). Uncapped, a keyframe of a 4K screen of
            // text came out at ~790 KB: two seconds of the whole budget in one
            // burst, which the network and the SFU answered by dropping
            // packets, and the viewer saw a corrupted, blocky picture (#47).
            // Capped, the first frame is softer and the static parts sharpen
            // in the frames that follow.
            max_intra_bitrate_pct: Some(3000),
            ..Default::default()
        }),
    );
    config.fps_numerator = SCREEN_SEND_FPS as usize;
    config.fps_denominator = 1;
    config.target_bitrate = SCREEN_SEND_BITRATE_BPS as usize;
    // Realtime is the only sensible deadline for a live share: a slower one
    // adds latency the far side sees as a frozen screen.
    config.deadline = vpx::EncodingDeadline::Realtime;
    config.cpu_used = Some(8);
    // Constant bitrate keeps the stream inside what the send descriptor
    // promised the SFU; VBR overshot it on every keyframe.
    config.rate_control = vpx::RateControlMode::Cbr;
    config.min_quantizer = 2;
    config.max_quantizer = 56;
    config.error_resilient = true;
    // Receivers ask for a keyframe when they join or lose packets (PLI/FIR,
    // answered in the capture loop), so the periodic one is only a safety
    // net. Every two seconds, as before, spent most of the bitrate on
    // keyframes of a screen that was not changing.
    config.keyframe_interval = std::num::NonZeroUsize::new(SCREEN_SEND_FPS as usize * 10);
    config.lag_in_frames = None;
    // No lookahead in realtime, but frame threads still spread the macroblock
    // work: without them a 1080p30 encode sits on a single core.
    config.threads = std::num::NonZeroUsize::new(
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1)
            .min(8),
    );
    config
}

/// Splits a packed I420 buffer into its three planes.
#[cfg(feature = "vp8")]
fn split_planes(i420: &[u8], width: usize, height: usize) -> (&[u8], &[u8], &[u8]) {
    let y_size = width * height;
    let uv_size = ((width + 1) / 2) * ((height + 1) / 2);
    let (y, rest) = i420.split_at(y_size);
    let (u, v) = rest.split_at(uv_size);
    (y, u, v)
}

/// Largest even size that fits inside `max_w` x `max_h` preserving the source
/// aspect ratio. libvpx wants even dimensions, so both sides are rounded down
/// to even. Returns `(0, 0)` for a degenerate source.
#[cfg(feature = "vp8")]
pub(crate) fn fit_within(src_w: u32, src_h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 || max_w == 0 || max_h == 0 {
        return (0, 0);
    }
    let scale = (max_w as f32 / src_w as f32)
        .min(max_h as f32 / src_h as f32)
        .min(1.0);
    let w = ((src_w as f32 * scale) as u32) & !1;
    let h = ((src_h as f32 * scale) as u32) & !1;
    (w, h)
}

/// Downscales a packed 4-byte-per-pixel frame and converts it to packed I420.
///
/// Each output pixel is the average of the source area it covers (a box
/// filter), for any ratio: the source is 3840x2160 on a 4K screen, the target
/// 1920x1080. Nearest-neighbour sampling, used before, kept one source pixel in
/// four on a 2x downscale and dropped the rest, so the one-pixel strokes of
/// text vanished or turned into stairs and shared text was unreadable (#47).
/// Averaging keeps every stroke, as a softer line.
///
/// The coefficients are BT.601 limited range in fixed point. `order` says
/// whether the source bytes are RGBA (the `xcap` crate) or BGRA (the X
/// server's ZPixmap on a little-endian host). `width` and `height` must be
/// even, because libvpx's plane strides depend on it.
#[cfg(feature = "vp8")]
pub(crate) fn convert_to_i420(
    src: &[u8],
    src_width: usize,
    src_height: usize,
    width: usize,
    height: usize,
    order: PixelOrder,
) -> Option<Vec<u8>> {
    if width == 0 || height == 0 || width % 2 != 0 || height % 2 != 0 {
        return None;
    }
    if src_width == 0 || src_height == 0 || width > src_width || height > src_height {
        return None;
    }
    if src.len() < src_width.checked_mul(src_height)?.checked_mul(4)? {
        return None;
    }

    let rgb = box_downscale(src, src_width, src_height, width, height, order);

    let y_plane_size = width * height;
    let uv_width = width / 2;
    let uv_plane_size = uv_width * (height / 2);
    let mut yuv = vec![0u8; y_plane_size + uv_plane_size * 2];
    let (y_plane, rest) = yuv.split_at_mut(y_plane_size);
    let (u_plane, v_plane) = rest.split_at_mut(uv_plane_size);

    let mut row = 0;
    while row < height {
        let top = row * width;
        let bottom = top + width;
        let uv_row = (row / 2) * uv_width;
        let mut col = 0;
        while col < width {
            let px = |i: usize| {
                let o = i * 3;
                (rgb[o] as u32, rgb[o + 1] as u32, rgb[o + 2] as u32)
            };
            let (r0, g0, b0) = px(top + col);
            let (r1, g1, b1) = px(top + col + 1);
            let (r2, g2, b2) = px(bottom + col);
            let (r3, g3, b3) = px(bottom + col + 1);

            y_plane[top + col] = ((66 * r0 + 129 * g0 + 25 * b0 + 128) >> 8) as u8 + 16;
            y_plane[top + col + 1] = ((66 * r1 + 129 * g1 + 25 * b1 + 128) >> 8) as u8 + 16;
            y_plane[bottom + col] = ((66 * r2 + 129 * g2 + 25 * b2 + 128) >> 8) as u8 + 16;
            y_plane[bottom + col + 1] = ((66 * r3 + 129 * g3 + 25 * b3 + 128) >> 8) as u8 + 16;

            let r = (r0 + r1 + r2 + r3) >> 2;
            let g = (g0 + g1 + g2 + g3) >> 2;
            let b = (b0 + b1 + b2 + b3) >> 2;

            let uv = uv_row + col / 2;
            u_plane[uv] =
                (((-38 * r as i32 - 74 * g as i32 + 112 * b as i32 + 128) >> 8) + 128) as u8;
            v_plane[uv] =
                (((112 * r as i32 - 94 * g as i32 - 18 * b as i32 + 128) >> 8) + 128) as u8;

            col += 2;
        }
        row += 2;
    }

    Some(yuv)
}

/// Area-averages a packed 4-byte-per-pixel frame down to `width` x `height`,
/// returning packed RGB (3 bytes a pixel).
///
/// Output pixel `x` covers source columns `x*sw/w .. (x+1)*sw/w` (at least
/// one), rows likewise; every source pixel is read once. Bands of output rows
/// run on separate threads: a 4K frame is 8.3 million pixels, too many for
/// one core at 30 fps.
#[cfg(feature = "vp8")]
fn box_downscale(
    src: &[u8],
    src_width: usize,
    src_height: usize,
    width: usize,
    height: usize,
    order: PixelOrder,
) -> Vec<u8> {
    let (ri, bi) = match order {
        PixelOrder::Rgba => (0usize, 2usize),
        PixelOrder::Bgra => (2usize, 0usize),
    };
    let span = |i: usize, src_len: usize, dst_len: usize| {
        let a = i * src_len / dst_len;
        let b = ((i + 1) * src_len / dst_len).max(a + 1);
        (a, b)
    };
    let cols: Vec<(usize, usize)> = (0..width).map(|x| span(x, src_width, width)).collect();
    let stride = src_width * 4;

    let mut out = vec![0u8; width * height * 3];
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 8);
    let band = height.div_ceil(threads);
    std::thread::scope(|scope| {
        for (band_no, chunk) in out.chunks_mut(band * width * 3).enumerate() {
            let cols = &cols;
            scope.spawn(move || {
                let first = band_no * band;
                let mut sums = vec![0u32; width * 3];
                for (k, out_row) in chunk.chunks_mut(width * 3).enumerate() {
                    let (y0, y1) = span(first + k, src_height, height);
                    sums.iter_mut().for_each(|v| *v = 0);
                    for sy in y0..y1 {
                        let line = &src[sy * stride..sy * stride + stride];
                        for (x, &(x0, x1)) in cols.iter().enumerate() {
                            let (mut r, mut g, mut b) = (0u32, 0u32, 0u32);
                            for p in line[x0 * 4..x1 * 4].chunks_exact(4) {
                                r += p[ri] as u32;
                                g += p[1] as u32;
                                b += p[bi] as u32;
                            }
                            sums[x * 3] += r;
                            sums[x * 3 + 1] += g;
                            sums[x * 3 + 2] += b;
                        }
                    }
                    for (x, &(x0, x1)) in cols.iter().enumerate() {
                        let n = ((x1 - x0) * (y1 - y0)) as u32;
                        for c in 0..3 {
                            out_row[x * 3 + c] = ((sums[x * 3 + c] + n / 2) / n) as u8;
                        }
                    }
                }
            });
        }
    });
    out
}

#[cfg(all(test, feature = "vp8"))]
mod encoder_roundtrip {
    use super::*;

    #[test]
    fn encoded_vp8_decodes() {
        let (w, h) = (64u32, 64u32);
        let mut enc = build_encoder(w, h).expect("encoder");
        let y = vec![16u8; (w * h) as usize];
        let uv = vec![128u8; ((w / 2) * (h / 2)) as usize];
        enc.encode(
            &shiguredo_libvpx::ImageData::I420 {
                y: &y,
                u: &uv,
                v: &uv,
            },
            &shiguredo_libvpx::EncodeOptions {
                force_keyframe: true,
            },
        )
        .expect("encode");
        let frame = enc.next_frame().expect("frame").data().to_vec();
        assert!(!frame.is_empty(), "empty frame");
        let mut dec = shiguredo_libvpx::Decoder::new(shiguredo_libvpx::DecoderConfig::new(
            shiguredo_libvpx::DecoderCodec::Vp8,
        ))
        .expect("decoder");
        dec.decode(&frame).expect("decode");
    }
}

#[cfg(all(test, feature = "vp8"))]
mod i420_conversion {
    use super::*;
    use crate::calls::screen::capture::PixelOrder;

    const W: usize = 1920;
    const H: usize = 1200;

    /// Thread CPU time, to see the compute cost independently of how long the
    /// thread was descheduled on a loaded machine.
    fn thread_cpu_ns() -> u128 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        unsafe {
            libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts);
        }
        ts.tv_sec as u128 * 1_000_000_000 + ts.tv_nsec as u128
    }

    fn solid(r: u8, g: u8, b: u8) -> Vec<u8> {
        let mut rgba = vec![0u8; W * H * 4];
        for px in rgba.chunks_exact_mut(4) {
            px[0] = r;
            px[1] = g;
            px[2] = b;
            px[3] = 255;
        }
        rgba
    }

    fn planes(yuv: &[u8]) -> (&[u8], &[u8], &[u8]) {
        split_planes(yuv, W, H)
    }

    #[test]
    fn solid_colours_map_to_bt601_limited_range() {
        for (name, (r, g, b), (ey, eu, ev)) in [
            ("black", (0, 0, 0), (16u8, 128u8, 128u8)),
            ("white", (255, 255, 255), (235, 128, 128)),
            ("red", (255, 0, 0), (82, 90, 240)),
            ("green", (0, 255, 0), (144, 54, 34)),
            ("blue", (0, 0, 255), (41, 240, 110)),
        ] {
            let yuv = convert_to_i420(&solid(r, g, b), W, H, W, H, PixelOrder::Rgba).expect("i420");
            let (y, u, v) = planes(&yuv);
            assert_eq!(y[0], ey, "{name}: Y");
            assert_eq!(u[0], eu, "{name}: U");
            assert_eq!(v[0], ev, "{name}: V");
        }
    }

    #[test]
    fn bgra_source_matches_rgba() {
        let rgba = solid(200, 100, 50);
        let mut bgra = rgba.clone();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let a = convert_to_i420(&rgba, W, H, W, H, PixelOrder::Rgba).expect("rgba");
        let b = convert_to_i420(&bgra, W, H, W, H, PixelOrder::Bgra).expect("bgra");
        assert_eq!(a, b, "BGRA must convert to the same I420 as RGBA");
    }

    #[test]
    fn downscale_averages_the_covered_source_pixels() {
        // A 4x2 source downscaled to 2x2: each output pixel is the mean of the
        // two source pixels it covers, not one of them.
        let values = [[10u8, 30, 20, 60], [30, 50, 40, 80]];
        let mut src = vec![0u8; 4 * 2 * 4];
        for (row, cols) in values.iter().enumerate() {
            for (col, r) in cols.iter().enumerate() {
                let i = (row * 4 + col) * 4;
                src[i] = *r;
                src[i + 3] = 255;
            }
        }
        let yuv = convert_to_i420(&src, 4, 2, 2, 2, PixelOrder::Rgba).expect("i420");
        let (y, _, _) = split_planes(&yuv, 2, 2);
        let luma = |r: u32| (((66 * r + 128) >> 8) + 16) as u8;
        assert_eq!(y, &[luma(20), luma(40), luma(40), luma(60)]);
    }

    #[test]
    fn a_one_pixel_stroke_survives_the_downscale() {
        // #47: on a 4K screen a text stroke is one pixel wide. Halving the
        // frame by sampling dropped every odd column, so a stroke there
        // vanished. Averaging must keep it, at half intensity.
        let (sw, sh, w, h) = (16usize, 8usize, 8usize, 4usize);
        let mut src = vec![255u8; sw * sh * 4];
        for row in 0..sh {
            let i = (row * sw + 5) * 4; // an odd column: the old sampler skipped it
            src[i..i + 3].copy_from_slice(&[0, 0, 0]);
        }
        let yuv = convert_to_i420(&src, sw, sh, w, h, PixelOrder::Rgba).expect("i420");
        let (y, _, _) = split_planes(&yuv, w, h);
        let white = y[0];
        for row in 0..h {
            let stroke = y[row * w + 2]; // output column 2 covers source 4..6
            assert!(
                (stroke as i32) < white as i32 - 80,
                "row {row}: stroke {stroke} vs white {white}"
            );
            assert_eq!(y[row * w + 3], white, "the next column stays white");
        }
    }

    #[test]
    fn fit_within_keeps_the_aspect_ratio_and_stays_even() {
        assert_eq!(fit_within(3840, 2400, 1920, 1080), (1728, 1080));
        assert_eq!(fit_within(1920, 1200, 1920, 1080), (1728, 1080));
        assert_eq!(fit_within(1280, 720, 1920, 1080), (1280, 720));
        assert_eq!(fit_within(0, 720, 1920, 1080), (0, 0));
    }

    #[test]
    #[ignore]
    fn measure_capture() {
        let screens = crate::calls::screen::monitors::Monitor::all().expect("screens");
        let screen = screens.first().expect("at least one screen");
        let _ = screen.capture();
        let n = 20u32;
        let start = std::time::Instant::now();
        for _ in 0..n {
            let img = screen.capture().expect("capture");
            std::hint::black_box(img.rgba());
        }
        println!(
            "capture {}x{}: {:?}/frame",
            screen.display_info.width,
            screen.display_info.height,
            start.elapsed() / n
        );

        let small = std::time::Instant::now();
        for _ in 0..n {
            let img = screen.capture_area(0, 0, 320, 200).expect("area");
            std::hint::black_box(img.rgba());
        }
        println!("capture 320x200: {:?}/frame", small.elapsed() / n);
    }

    #[test]
    #[ignore]
    fn measure_pipeline() {
        let mut source = crate::calls::screen::capture::open(None).expect("capture");
        let (sw, sh) = source.dimensions();
        let (dw, dh) = fit_within(sw, sh, 1920, 1080);

        source.capture().expect("warmup");
        let n = 60usize;

        let mut samples = Vec::with_capacity(n);
        for _ in 0..n {
            let t = std::time::Instant::now();
            source.capture().expect("capture");
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "capture-only {sw}x{sh}: min {:.2} / p50 {:.2} / avg {:.2} ms/frame",
            samples[0],
            samples[n / 2],
            samples.iter().sum::<f64>() / n as f64,
        );

        let mut samples = Vec::with_capacity(n);
        for _ in 0..n {
            let t = std::time::Instant::now();
            source.capture().expect("capture");
            let yuv = convert_to_i420(
                source.bytes(),
                sw as usize,
                sh as usize,
                dw as usize,
                dh as usize,
                source.pixel_order(),
            )
            .expect("convert");
            std::hint::black_box(&yuv);
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pipeline capture+convert {sw}x{sh} -> {dw}x{dh}: min {:.2} / p50 {:.2} / avg {:.2} ms/frame",
            samples[0],
            samples[n / 2],
            samples.iter().sum::<f64>() / n as f64,
        );

        let frozen = source.bytes().to_vec();
        let mut samples = Vec::with_capacity(n);
        let mut cpu = Vec::with_capacity(n);
        for _ in 0..n {
            let t = std::time::Instant::now();
            let c = thread_cpu_ns();
            let yuv = convert_to_i420(
                &frozen,
                sw as usize,
                sh as usize,
                dw as usize,
                dh as usize,
                source.pixel_order(),
            )
            .expect("convert");
            cpu.push((thread_cpu_ns() - c) as f64 / 1_000_000.0);
            std::hint::black_box(&yuv);
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        cpu.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "convert-only {sw}x{sh} -> {dw}x{dh}: min {:.2} / p50 {:.2} / avg {:.2} ms/frame (cpu min {:.2} / p50 {:.2})",
            samples[0],
            samples[n / 2],
            samples.iter().sum::<f64>() / n as f64,
            cpu[0],
            cpu[n / 2],
        );

        let screens = crate::calls::screen::monitors::Monitor::all().expect("screens");
        let screen = screens
            .iter()
            .find(|s| s.display_info.is_primary)
            .or_else(|| screens.first())
            .expect("at least one screen");
        let first = screen.capture().expect("capture");
        let (osw, osh) = (first.width(), first.height());
        let (odw, odh) = fit_within(osw, osh, 1920, 1080);
        let m = 3usize;
        let mut samples = Vec::with_capacity(m);
        for _ in 0..m {
            let t = std::time::Instant::now();
            let img = screen.capture().expect("capture");
            let yuv = convert_to_i420(
                img.rgba(),
                osw as usize,
                osh as usize,
                odw as usize,
                odh as usize,
                PixelOrder::Rgba,
            )
            .expect("convert");
            std::hint::black_box(&yuv);
            samples.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "pipeline [xcap] capture+convert {osw}x{osh} -> {odw}x{odh}: min {:.2} / p50 {:.2} / avg {:.2} ms/frame",
            samples[0],
            samples[m / 2],
            samples.iter().sum::<f64>() / m as f64,
        );
    }

    #[test]
    #[ignore]
    fn measure_encode() {
        let (w, h) = fit_within(3840, 2400, 1920, 1080);
        let mut enc = build_encoder(w, h).expect("encoder");
        let mut y = vec![0u8; (w * h) as usize];
        for (i, b) in y.iter_mut().enumerate() {
            *b = (i.wrapping_mul(2_654_435_761) >> 13) as u8;
        }
        let uv: Vec<u8> = (0..((w / 2) * (h / 2)) as usize)
            .map(|i| (i.wrapping_mul(40_503) >> 7) as u8)
            .collect();
        let frame = shiguredo_libvpx::ImageData::I420 {
            y: &y,
            u: &uv,
            v: &uv,
        };
        enc.encode(
            &frame,
            &shiguredo_libvpx::EncodeOptions {
                force_keyframe: true,
            },
        )
        .expect("encode");
        while enc.next_frame().is_some() {}
        let n = 60u32;
        let start = std::time::Instant::now();
        for i in 1..=n {
            enc.encode(
                &frame,
                &shiguredo_libvpx::EncodeOptions {
                    force_keyframe: i % 30 == 0,
                },
            )
            .expect("encode");
            while enc.next_frame().is_some() {}
        }
        println!("encode {w}x{h}: {:?}/frame", start.elapsed() / n);
    }

    #[test]
    fn converts_1080p_in_a_reasonable_time() {
        let rgba = solid(120, 130, 140);
        let start = std::time::Instant::now();
        for _ in 0..10 {
            let out = convert_to_i420(&rgba, W, H, W, H, PixelOrder::Rgba).expect("i420");
            assert_eq!(out.len(), W * H + (W / 2) * (H / 2) * 2);
            std::hint::black_box(&out);
        }
        println!("convert_to_i420 {W}x{H}: {:?}/frame", start.elapsed() / 10);
    }
}

/// Measures what a viewer gets from a shared 4K screen full of text (#47):
/// conversion time, encoded size and fidelity (luma PSNR against the frame
/// that went in) for the keyframe and after a second of static frames.
/// `cargo test --features mods --bin slaq text_share -- --ignored --nocapture`
#[cfg(all(test, feature = "vp8"))]
mod text_share {
    use super::*;
    use shiguredo_libvpx as vpx;

    /// A 3840x2160 white screen with rows of dark one-pixel-stroke "glyphs"
    /// (8x14 cells), like small text at 100% scaling on a 4K monitor.
    fn text_screen(sw: usize, sh: usize) -> Vec<u8> {
        let mut px = vec![255u8; sw * sh * 4];
        let mut seed = 0x2545_f491_u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed
        };
        let mut dot = |x: usize, y: usize| {
            let i = (y * sw + x) * 4;
            px[i..i + 3].copy_from_slice(&[30, 30, 30]);
        };
        for line in (40..sh - 20).step_by(20) {
            for cell in (20..sw - 20).step_by(9) {
                if rnd() % 7 == 0 {
                    continue; // a space
                }
                for _ in 0..3 {
                    let r = rnd();
                    let (x, y) = (cell + (r % 7) as usize, line + ((r >> 8) % 13) as usize);
                    if r & 0x1_0000 != 0 {
                        for k in 0..(4 + (r >> 20) % 8) as usize {
                            dot(x, (y + k).min(line + 13));
                        }
                    } else {
                        for k in 0..(2 + (r >> 20) % 5) as usize {
                            dot((x + k).min(cell + 7), y);
                        }
                    }
                }
            }
        }
        px
    }

    fn psnr(a: &[u8], b: &[u8]) -> f64 {
        let mse = a
            .iter()
            .zip(b)
            .map(|(&x, &y)| {
                let d = x as f64 - y as f64;
                d * d
            })
            .sum::<f64>()
            / a.len() as f64;
        if mse == 0.0 {
            99.0
        } else {
            10.0 * (255.0 * 255.0 / mse).log10()
        }
    }

    fn run(
        label: &str,
        config: vpx::EncoderConfig,
        y_in: &[u8],
        u: &[u8],
        v: &[u8],
        w: usize,
        h: usize,
    ) {
        let fps = config.fps_numerator;
        let mut enc = vpx::Encoder::new(config).expect("encoder");
        let mut dec =
            vpx::Decoder::new(vpx::DecoderConfig::new(vpx::DecoderCodec::Vp8)).expect("decoder");
        let frame = vpx::ImageData::I420 { y: y_in, u, v };
        let mut sizes = Vec::new();
        let mut quality = Vec::new();
        let start = std::time::Instant::now();
        let n = fps * 4;
        for i in 0..n {
            // A keyframe at 0 s and, like a receiver's request, at 2 s.
            let key = i == 0 || i == fps * 2;
            enc.encode(
                &frame,
                &vpx::EncodeOptions {
                    force_keyframe: key,
                },
            )
            .expect("encode");
            let mut packets = Vec::new();
            while let Some(f) = enc.next_frame() {
                packets.push(f.data().to_vec());
            }
            sizes.push(packets.iter().map(Vec::len).sum::<usize>());
            let mut last = quality.last().copied().unwrap_or(0.0);
            for p in &packets {
                dec.decode(p).expect("decode");
                while let Some(d) = dec.next_frame().expect("frame") {
                    let (stride, plane) = (d.y_stride(), d.y_plane());
                    let mut y_out = vec![0u8; w * h];
                    for row in 0..h {
                        y_out[row * w..row * w + w]
                            .copy_from_slice(&plane[row * stride..row * stride + w]);
                    }
                    last = psnr(y_in, &y_out);
                }
            }
            quality.push(last);
        }
        let ms = start.elapsed().as_secs_f64() * 1000.0 / n as f64;
        let peak_kbps = sizes
            .windows(fps)
            .map(|win| win.iter().sum::<usize>() * 8 / 1000)
            .max()
            .unwrap_or(0);
        let dropped = sizes.iter().filter(|&&b| b == 0).count();
        println!(
            "{label:<32} key {:>6} B | {:>4.1} dB @0 {:>4.1} @1s {:>4.1} @2s+1 {:>4.1} @4s | peak {:>5} kbps | dropped {dropped:>2} | {ms:>4.1} ms",
            sizes[0],
            quality[0],
            quality[fps - 1],
            quality[fps * 2 + 1],
            quality[n - 1],
            peak_kbps,
        );
    }

    #[test]
    #[ignore]
    fn measure_text_share() {
        // SLAQ_TEXT_SHARE_PNG: a real screenshot instead of the synthetic
        // worst case (every pixel of 4K covered by random strokes).
        let (src, sw, sh) = match std::env::var("SLAQ_TEXT_SHARE_PNG")
            .ok()
            .filter(|p| !p.is_empty())
        {
            Some(path) => {
                let img = image::open(&path).expect("png").to_rgba8();
                let (w, h) = img.dimensions();
                println!("source {path}: {w}x{h}");
                (img.into_raw(), w as usize, h as usize)
            }
            None => (text_screen(3840, 2160), 3840, 2160),
        };
        let (w, h) = fit_within(sw as u32, sh as u32, 1920, 1080);
        let (w, h) = (w as usize, h as usize);
        let t = std::time::Instant::now();
        let yuv = convert_to_i420(&src, sw, sh, w, h, PixelOrder::Rgba).expect("i420");
        println!(
            "convert {sw}x{sh} -> {w}x{h}: {:.1} ms",
            t.elapsed().as_secs_f64() * 1000.0
        );
        let (y, u, v) = split_planes(&yuv, w, h);

        // The settings 0.11.15 shipped with, for comparison.
        let before = || {
            let mut c = encoder_config(w as u32, h as u32);
            c.codec = vpx::CodecConfig::Vp8(vpx::Vp8Config::default());
            c.rate_control = vpx::RateControlMode::Vbr;
            c.min_quantizer = 0;
            c.max_quantizer = 63;
            c.keyframe_interval = std::num::NonZeroUsize::new(SCREEN_SEND_FPS as usize * 2);
            c
        };
        run("0.11.15", before(), y, u, v, w, h);
        run("now", encoder_config(w as u32, h as u32), y, u, v, w, h);
    }
}
