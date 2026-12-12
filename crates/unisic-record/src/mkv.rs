// The recorder's framing of ffmpeg's stdin, after unisic/src/record/MatroskaRawStream.h:
// a streamed Matroska file with one raw video track, each frame in its own Cluster
// stamped with the time the app sampled it. Plain rawvideo has no timestamps, so a
// sample dropped under encoder backpressure would delete 1/fps of time from the file.

fn put_size(out: &mut Vec<u8>, size: u64) {
    // Always an 8-byte vint: a 4K frame is past what a shorter one holds.
    out.push(0x01);
    out.extend_from_slice(&size.to_be_bytes()[1..]);
}

fn element(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    put_size(&mut out, payload.len() as u64);
    out.extend_from_slice(payload);
    out
}

fn uint(id: &[u8], value: u64) -> Vec<u8> {
    element(id, &value.to_be_bytes())
}

/// The stream header, written once before the first frame. `fourcc` is what ffmpeg's
/// raw decoder looks up: "BGRA", "BGR\0", "RGBA" or "RGB\0".
pub fn header(width: u32, height: u32, fourcc: [u8; 4], fps: u32) -> Vec<u8> {
    let ebml = [
        uint(b"\x42\x86", 1), // EBMLVersion
        uint(b"\x42\xF7", 1), // EBMLReadVersion
        uint(b"\x42\xF2", 4), // EBMLMaxIDLength
        uint(b"\x42\xF3", 8), // EBMLMaxSizeLength
        element(b"\x42\x82", b"matroska"),
        uint(b"\x42\x87", 4), // DocTypeVersion
        uint(b"\x42\x85", 2), // DocTypeReadVersion
    ]
    .concat();
    let info = [
        uint(b"\x2A\xD7\xB1", 1_000_000), // 1 ms ticks
        element(b"\x4D\x80", b"Unisic"),
        element(b"\x57\x41", b"Unisic"),
    ]
    .concat();
    let video = [uint(b"\xB0", width as u64), uint(b"\xBA", height as u64), element(b"\x2E\xB5\x24", &fourcc)].concat();
    let track = [
        uint(b"\xD7", 1),     // TrackNumber
        uint(b"\x73\xC5", 1), // TrackUID
        uint(b"\x83", 1),     // TrackType: video
        element(b"\x86", b"V_UNCOMPRESSED"),
        uint(b"\x23\xE3\x83", 1_000_000_000 / fps.max(1) as u64), // DefaultDuration, ns
        element(b"\xE0", &video),
    ]
    .concat();
    let mut out = element(b"\x1A\x45\xDF\xA3", &ebml);
    // A Segment of unknown size, so it grows until the pipe closes.
    out.extend_from_slice(b"\x18\x53\x80\x67\x01\xFF\xFF\xFF\xFF\xFF\xFF\xFF");
    out.extend(element(b"\x15\x49\xA9\x66", &info));
    out.extend(element(b"\x16\x54\xAE\x6B", &element(b"\xAE", &track)));
    out
}

/// What goes in front of one frame's pixels: a Cluster at `pts_ms` holding one keyframe
/// SimpleBlock of track 1. The pixels follow as their own write.
pub fn frame_header(pts_ms: u64, frame_bytes: usize) -> Vec<u8> {
    const TIMESTAMP: u64 = 1 + 8 + 8;
    const BLOCK_HEADER: u64 = 4; // track vint, int16 relative time, flags
    let mut out = b"\x1F\x43\xB6\x75".to_vec();
    put_size(&mut out, TIMESTAMP + 1 + 8 + BLOCK_HEADER + frame_bytes as u64);
    out.push(0xE7);
    put_size(&mut out, 8);
    out.extend_from_slice(&pts_ms.to_be_bytes());
    out.push(0xA3);
    put_size(&mut out, BLOCK_HEADER + frame_bytes as u64);
    out.extend_from_slice(&[0x81, 0x00, 0x00, 0x80]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Write, process::{Command, Stdio}};

    // The real binary decides whether the framing is right; without ffmpeg there is nothing to check.
    #[test]
    fn ffmpeg_reads_size_order_and_timestamps() {
        let Ok(ffmpeg) = crate::ffmpeg::find() else { return eprintln!("no ffmpeg, skipped") };
        let mut stream = header(2, 1, *b"BGR\0", 30);
        // Blue then red in the first pixel, 1 ms apart: a burst must survive intact.
        for (pts, pixel) in [(0u64, [255u8, 0, 0, 0]), (1, [0, 0, 255, 0]), (500, [0, 255, 0, 0])] {
            stream.extend(frame_header(pts, 8));
            stream.extend_from_slice(&pixel);
            stream.extend_from_slice(&pixel);
        }
        let run = |out_args: &[&str]| {
            let mut child = Command::new(&ffmpeg)
                .args(["-v", "error", "-f", "matroska", "-i", "-", "-fps_mode", "passthrough"])
                .args(out_args)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.take().unwrap().write_all(&stream).unwrap();
            let out = child.wait_with_output().unwrap();
            assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            out.stdout
        };
        let text = String::from_utf8(run(&["-c", "copy", "-f", "framecrc", "-"])).unwrap();
        assert!(text.contains("#dimensions 0: 2x1"), "{text}");
        let pts: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).map(|l| l.split(',').nth(2).unwrap().trim()).collect();
        assert_eq!(pts, ["0", "1", "500"], "{text}");
        // BGR0 in, RGB out: blue, red, green, each pixel twice.
        let rgb = run(&["-f", "rawvideo", "-pix_fmt", "rgb24", "-"]);
        assert_eq!(rgb, [[0, 0, 255, 0, 0, 255], [255, 0, 0, 255, 0, 0], [0, 255, 0, 0, 255, 0]].concat());
    }
}
