// KWin's org.kde.KWin.ScreenShot2, after unisic/src/capture/KWinScreenShot2.cpp:
// the reply carries the metadata, the pixels arrive raw on a pipe we pass in.

use crate::{Image, Target};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use std::{
    collections::HashMap,
    fs,
    io::{self, PipeReader, Read},
    path::PathBuf,
    process::{Command, Stdio},
};
use zbus::{
    blocking::Connection,
    zvariant::{Fd, OwnedValue, Value},
};

pub const APP_ID: &str = "app.unisic.UnisicGpui";

pub fn capture(bus: &Connection, target: &Target) -> Result<Image, String> {
    let (mut reader, writer) = io::pipe().map_err(|e| format!("pipe: {e}"))?;
    let options = HashMap::from([
        ("include-cursor", Value::from(false)),
        ("include-decoration", Value::from(true)),
        ("include-shadow", Value::from(false)),
        ("native-resolution", Value::from(true)),
    ]);
    let fd = Fd::from(&writer);
    let (dest, path, iface) = (Some("org.kde.KWin"), "/org/kde/KWin/ScreenShot2", Some("org.kde.KWin.ScreenShot2"));
    let reply = match target {
        Target::FullScreen => bus.call_method(dest, path, iface, "CaptureWorkspace", &(options, fd)),
        Target::ActiveWindow => bus.call_method(dest, path, iface, "CaptureActiveWindow", &(options, fd)),
        Target::Screen(name) => bus.call_method(dest, path, iface, "CaptureScreen", &(name, options, fd)),
    };
    // KWin has its own copy now; ours would keep a stalled KWin from reading as EOF.
    drop(writer);
    let meta: HashMap<String, OwnedValue> =
        reply.and_then(|r| r.body().deserialize()).map_err(|e| e.to_string())?;
    let num = |key: &str| {
        meta.get(key).and_then(|v| u32::try_from(v).ok()).ok_or_else(|| format!("reply has no {key}"))
    };
    let (width, height, stride, format) = (num("width")?, num("height")?, num("stride")? as usize, num("format")?);
    let len = stride.checked_mul(height as usize).ok_or("image size overflows")?;
    let mut raw = vec![0; len];
    read_full(&mut reader, &mut raw)?;
    raw_to_image(raw, width, height, stride, format)
}

fn read_full(pipe: &mut PipeReader, buf: &mut [u8]) -> Result<(), String> {
    let mut got = 0;
    while got < buf.len() {
        // A KWin that stalls without closing its end would otherwise hang this thread for good.
        match poll(&mut [PollFd::new(&*pipe, PollFlags::IN)], Some(&Timespec { tv_sec: 30, tv_nsec: 0 })) {
            Ok(0) => return Err("timed out reading the image from KWin".into()),
            Ok(_) => {}
            Err(rustix::io::Errno::INTR) => continue,
            Err(e) => return Err(format!("poll: {e}")),
        }
        match pipe.read(&mut buf[got..]) {
            Ok(0) => return Err(format!("KWin closed the pipe after {got} of {} bytes", buf.len())),
            Ok(n) => got += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(format!("reading the pipe: {e}")),
        }
    }
    Ok(())
}

/// Rows of `stride` bytes in a QImage format (KWin sends its enum value) to packed
/// straight RGBA, in place.
fn raw_to_image(mut raw: Vec<u8>, width: u32, height: u32, stride: usize, format: u32) -> Result<Image, String> {
    // (blue first in memory, alpha kept, alpha premultiplied); ARGB32 is BGRA on little-endian.
    let (bgr, alpha, premultiplied) = match format {
        4 => (true, false, false),   // RGB32
        5 => (true, true, false),    // ARGB32
        6 => (true, true, true),     // ARGB32_Premultiplied
        16 => (false, false, false), // RGBX8888
        17 => (false, true, false),  // RGBA8888
        18 => (false, true, true),   // RGBA8888_Premultiplied
        _ => return Err(format!("unsupported pixel format {format}")),
    };
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || stride < w * 4 || raw.len() < stride * h {
        return Err(format!("bad image metadata {width}x{height}, stride {stride}"));
    }
    for y in 0..h {
        for x in 0..w {
            // The write index never passes the read index, so packing in place is safe.
            let (i, o) = (y * stride + x * 4, (y * w + x) * 4);
            let [c0, g, c2, a] = [raw[i], raw[i + 1], raw[i + 2], raw[i + 3]];
            let (r, b) = if bgr { (c2, c0) } else { (c0, c2) };
            let a = if alpha { a } else { 255 };
            let un = |c: u8| {
                if premultiplied && a > 0 { ((c as u32 * 255 + a as u32 / 2) / a as u32).min(255) as u8 } else { c }
            };
            raw[o..o + 4].copy_from_slice(&[un(r), un(g), un(b), a]);
        }
    }
    raw.truncate(w * h * 4);
    Ok(Image::from_raw(width, height, raw).expect("buffer is exactly width * height * 4"))
}

/// KWin serves ScreenShot2 only to a process whose /proc/<pid>/exe is the Exec of an
/// installed .desktop file that lists the interface in X-KDE-DBUS-Restricted-Interfaces,
/// looked up in KDE's service cache. So this writes our own entry (app.unisic.UnisicGpui,
/// never the C++ app's) and rebuilds the cache. Returns the path when it wrote the file.
pub fn ensure_desktop_file() -> io::Result<Option<PathBuf>> {
    if !std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE")) {
        return Ok(None);
    }
    let dir = dirs::data_dir().ok_or_else(|| io::Error::other("no XDG data directory"))?.join("applications");
    let path = dir.join(format!("{APP_ID}.desktop"));
    let text = desktop_file_text(&std::env::current_exe()?.to_string_lossy());
    if fs::read_to_string(&path).is_ok_and(|old| old == text) {
        return Ok(None);
    }
    fs::create_dir_all(&dir)?;
    fs::write(&path, text)?;
    // Without the rebuild KWin would not see the entry until the next login.
    let status = Command::new("kbuildsycoca6").stdout(Stdio::null()).stderr(Stdio::null()).status()?;
    if !status.success() {
        return Err(io::Error::other(format!("kbuildsycoca6 {status}")));
    }
    Ok(Some(path))
}

fn desktop_file_text(exe: &str) -> String {
    // Quoted per the Desktop Entry spec: a bare path with a space breaks the entry and KWin's check.
    let exe = exe.replace('\\', "\\\\").replace('"', "\\\"");
    format!(
        "[Desktop Entry]\nType=Application\nName=Unisic GPUI\n\
         Comment=Screenshots, annotations, uploads and GIF recording\nExec=\"{exe}\"\n\
         Terminal=false\nCategories=Utility;Graphics;\n\
         X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn premultiplied_bgra_with_padded_rows() {
        // 2x2, stride 12: two BGRA pixels and 4 bytes of padding per row.
        let raw = vec![
            0, 0, 255, 255, /**/ 0, 64, 0, 128, /**/ 9, 9, 9, 9, //
            255, 0, 0, 255, /**/ 0, 0, 0, 0, /*  */ 9, 9, 9, 9,
        ];
        let image = raw_to_image(raw, 2, 2, 12, 6).unwrap();
        assert_eq!(image.as_raw(), &[255, 0, 0, 255, 0, 128, 0, 128, 0, 0, 255, 255, 0, 0, 0, 0]);
    }

    #[test]
    fn rgbx_drops_the_filler_byte() {
        let image = raw_to_image(vec![1, 2, 3, 0], 1, 1, 4, 16).unwrap();
        assert_eq!(image.as_raw(), &[1, 2, 3, 255]);
    }

    #[test]
    fn rejects_unknown_format_and_short_stride() {
        assert!(raw_to_image(vec![0; 4], 1, 1, 4, 13).is_err());
        assert!(raw_to_image(vec![0; 8], 2, 1, 4, 5).is_err());
    }

    #[test]
    fn desktop_file_quotes_exec() {
        let text = desktop_file_text("/home/a b/un\"isic");
        assert!(text.contains("\nExec=\"/home/a b/un\\\"isic\"\n"));
        assert!(text.contains("\nX-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2\n"));
        assert!(text.starts_with("[Desktop Entry]\n"));
    }
}
