// The clipboard without a focused window, after AppContext::copyImageToClipboard. A
// capture is often copied while no window of ours has the keyboard (the region overlay
// has just closed, or the window was hidden for the shot), and then the plain Wayland
// selection gpui uses is refused. So on Wayland the compositor's data-control protocol
// takes it, as KSystemClipboard does in the original, and wl-copy where that would not
// outlive us. Everything here blocks for a moment; call it off the UI thread. An Err
// means no backend here could take it, and the caller falls back to gpui's clipboard.

use std::path::Path;

/// A PNG as the image on the clipboard. Says which backend took it.
pub fn copy_image(png: Vec<u8>) -> Result<&'static str, String> {
    put(image_offers(png))
}

/// What `copy_image` offers.
pub fn image_offers(png: Vec<u8>) -> Offers {
    // Klipper skips images unless told otherwise, and then nothing holds the picture
    // once this process is gone.
    vec![("image/png", png), ("x-kde-force-image-copy", Vec::new())]
}

/// A saved GIF: its own bytes and the file, so a paste keeps it moving, and `png` (its
/// still) for programs that take no GIF.
pub fn copy_gif(path: &Path, png: Vec<u8>) -> Result<&'static str, String> {
    let gif = std::fs::read(path).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    return windows::copy_gif(path, &gif, &png);
    #[cfg(not(windows))]
    {
        // First the GIF: wl-copy, outside Plasma, offers only the first.
        let mut offers = vec![("image/gif", gif)];
        offers.extend(file_offers(path));
        offers.push(("image/png", png));
        put(offers)
    }
}

/// A file as a file manager copies one, for a recording.
pub fn copy_file(path: &Path) -> Result<&'static str, String> {
    #[cfg(windows)]
    return windows::copy_file(path);
    #[cfg(target_os = "macos")]
    return mac_copy_file(path);
    #[cfg(not(any(windows, target_os = "macos")))]
    put(file_offers(path))
}

/// What Finder puts on the pasteboard for a copied file. Images and text need nothing of
/// ours on macOS: the pasteboard takes them without a focused window, through gpui.
#[cfg(target_os = "macos")]
fn mac_copy_file(path: &Path) -> Result<&'static str, String> {
    let path = std::path::absolute(path).map_err(|e| e.to_string())?;
    let path = path.to_str().ok_or("the path is not UTF-8")?;
    let script = format!("set the clipboard to POSIX file \"{}\"", path.replace('\\', "\\\\").replace('"', "\\\""));
    let out = std::process::Command::new("/usr/bin/osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
    if out.status.success() { Ok("osascript") } else { Err(String::from_utf8_lossy(&out.stderr).trim().to_owned()) }
}

/// What `copy_file` offers.
pub fn file_offers(path: &Path) -> Offers {
    let uri = file_uri(path);
    vec![
        ("text/uri-list", format!("{uri}\r\n").into_bytes()),
        // What GTK file managers (Nautilus, Nemo) offer for a copied file.
        ("x-special/gnome-copied-files", format!("copy\n{uri}").into_bytes()),
        ("text/plain;charset=utf-8", path.to_string_lossy().into_owned().into_bytes()),
    ]
}

pub fn copy_text(text: &str) -> Result<&'static str, String> {
    put(["text/plain;charset=utf-8", "text/plain", "UTF8_STRING", "STRING", "TEXT"].map(|mime| (mime, text.as_bytes().to_vec())).into())
}

/// file:// with everything a drop target or a Markdown link could trip over escaped.
pub fn file_uri(path: &Path) -> String {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.into());
    let mut uri = String::from("file://");
    // A drive letter is not a host: file:///C:/...
    if !path.starts_with("/") {
        uri.push('/');
    }
    for b in path.to_string_lossy().replace('\\', "/").bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => uri.push(b as char),
            _ => uri.push_str(&format!("%{b:02X}")),
        }
    }
    uri
}

/// One clipboard copy: each mime type with its bytes.
pub type Offers = Vec<(&'static str, Vec<u8>)>;

#[cfg(windows)]
fn put(offers: Offers) -> Result<&'static str, String> {
    match offers.iter().find(|(mime, _)| *mime == "image/png") {
        Some((_, png)) => windows::copy_png(png),
        None => Err("text goes through gpui".into()),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn put(_: Offers) -> Result<&'static str, String> {
    Err("no clipboard backend of our own on this platform".into())
}

#[cfg(target_os = "linux")]
fn put(offers: Offers) -> Result<&'static str, String> {
    // On Plasma Klipper keeps what we offered after we exit. Elsewhere nothing does, so
    // wl-copy goes first there: it stays behind as the owner.
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_ascii_uppercase().contains("KDE"));
    let wl_copy = || wl_copy(offers[0].0, &offers[0].1).map(|()| "wl-copy");
    let first = if kde { Err("skipped on Plasma".into()) } else { wl_copy() };
    first
        .or_else(|a| data_control::own(offers.clone()).map(|()| "data-control").map_err(|b| format!("wl-copy: {a}; data-control: {b}")))
        .or_else(|e| if kde { wl_copy().map_err(|w| format!("{e}; wl-copy: {w}")) } else { Err(e) })
}

#[cfg(target_os = "linux")]
fn wl_copy(mime: &str, bytes: &[u8]) -> Result<(), String> {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return Err("not a Wayland session".into());
    }
    let mut child = Command::new("wl-copy")
        .args(["--type", mime])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = child.stdin.take().ok_or("no stdin").and_then(|mut stdin| stdin.write_all(bytes).map_err(|_| "it closed its input"));
    // wl-copy forks its server and the parent exits at once, so this does not wait on the clipboard.
    let status = child.wait().map_err(|e| e.to_string())?;
    sent?;
    if status.success() { Ok(()) } else { Err(status.to_string()) }
}

/// The data-control protocols: a selection set without a surface, a serial or the focus.
#[cfg(target_os = "linux")]
mod data_control {
    use super::Offers;
    use std::{fs::File, io::Write, sync::mpsc, thread};
    use wayland_client::{
        Connection, Dispatch, EventQueue, QueueHandle, event_created_child,
        globals::{GlobalList, GlobalListContents, registry_queue_init},
        protocol::{wl_registry::WlRegistry, wl_seat::WlSeat},
    };

    pub struct Owner {
        offers: Offers,
        lost: bool,
    }

    /// Takes the selection and serves it from a thread of its own until another client
    /// copies something. Returns once the compositor has the offer.
    pub fn own(offers: Offers) -> Result<(), String> {
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                let mut owner = Owner { offers, lost: false };
                let mut queue = match start(&mut owner) {
                    Ok(queue) => queue,
                    Err(e) => return drop(ready.send(Err(e))),
                };
                let _ = ready.send(Ok(()));
                while !owner.lost && queue.blocking_dispatch(&mut owner).is_ok() {}
            })
            .map_err(|e| e.to_string())?;
        started.recv().map_err(|e| e.to_string())?
    }

    fn start(owner: &mut Owner) -> Result<EventQueue<Owner>, String> {
        let connection = Connection::connect_to_env().map_err(|e| e.to_string())?;
        let (globals, mut queue) = registry_queue_init::<Owner>(&connection).map_err(|e| e.to_string())?;
        let seat: WlSeat = globals.bind(&queue.handle(), 1..=1, ()).map_err(|e| format!("no seat: {e}"))?;
        // The same protocol under two names: KWin 6.4 and later has only ext, older
        // wlroots only wlr.
        ext::offer(&globals, &queue.handle(), &seat, &owner.offers)
            .or_else(|_| wlr::offer(&globals, &queue.handle(), &seat, &owner.offers))
            .map_err(|()| "the compositor has no data-control protocol")?;
        // A refusal comes back as a protocol error on the next round trip.
        queue.roundtrip(owner).map_err(|e| e.to_string())?;
        if owner.lost { Err("the compositor cancelled the offer".into()) } else { Ok(queue) }
    }

    macro_rules! ignore {
        ($($object:ty: $data:ty),*) => {$(
            impl Dispatch<$object, $data> for Owner {
                fn event(_: &mut Self, _: &$object, _: <$object as wayland_client::Proxy>::Event, _: &$data, _: &Connection, _: &QueueHandle<Self>) {}
            }
        )*};
    }
    ignore!(WlRegistry: GlobalListContents, WlSeat: ());

    macro_rules! protocol {
        ($name:ident, $($path:ident)::+, $device:ident, $manager:ident, $offer:ident, $source:ident,
         $Device:ident, $Manager:ident, $Offer:ident, $Source:ident) => {
            mod $name {
                use super::*;
                use $($path)::+::{
                    $device::{self as device, $Device as Device},
                    $manager::$Manager as Manager,
                    $offer::$Offer as Offer,
                    $source::{self as source, $Source as Source},
                };

                pub fn offer(globals: &GlobalList, qh: &QueueHandle<Owner>, seat: &WlSeat, offers: &Offers) -> Result<(), ()> {
                    let manager: Manager = globals.bind(qh, 1..=1, ()).map_err(drop)?;
                    let device = manager.get_data_device(seat, qh, ());
                    let source = manager.create_data_source(qh, ());
                    for (mime, _) in offers {
                        source.offer(mime.to_string());
                    }
                    device.set_selection(Some(&source));
                    Ok(())
                }

                impl Dispatch<Source, ()> for Owner {
                    fn event(owner: &mut Self, source: &Source, event: source::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                        match event {
                            source::Event::Send { mime_type, fd } => {
                                let bytes = owner.offers.iter().find(|(mime, _)| *mime == mime_type).map(|(_, bytes)| bytes.clone());
                                // A reader that stalls must not stall the next paste; a closed pipe is its business.
                                thread::spawn(move || File::from(fd).write_all(&bytes.unwrap_or_default()));
                            }
                            source::Event::Cancelled => {
                                source.destroy();
                                owner.lost = true;
                            }
                            _ => {}
                        }
                    }
                }

                impl Dispatch<Device, ()> for Owner {
                    fn event(owner: &mut Self, _: &Device, event: device::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {
                        match event {
                            // Every selection is announced to us as well, ours included; not reading them.
                            device::Event::Selection { id: Some(offer) } | device::Event::PrimarySelection { id: Some(offer) } => offer.destroy(),
                            device::Event::Finished => owner.lost = true,
                            _ => {}
                        }
                    }

                    event_created_child!(Owner, Device, [device::EVT_DATA_OFFER_OPCODE => (Offer, ())]);
                }

                ignore!(Manager: (), Offer: ());
            }
        };
    }

    protocol!(
        ext, wayland_protocols::ext::data_control::v1::client,
        ext_data_control_device_v1, ext_data_control_manager_v1, ext_data_control_offer_v1, ext_data_control_source_v1,
        ExtDataControlDeviceV1, ExtDataControlManagerV1, ExtDataControlOfferV1, ExtDataControlSourceV1
    );
    protocol!(
        wlr, wayland_protocols_wlr::data_control::v1::client,
        zwlr_data_control_device_v1, zwlr_data_control_manager_v1, zwlr_data_control_offer_v1, zwlr_data_control_source_v1,
        ZwlrDataControlDeviceV1, ZwlrDataControlManagerV1, ZwlrDataControlOfferV1, ZwlrDataControlSourceV1
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // Replaces the session's clipboard, so only by hand:
    // cargo test -p unisic-after -- --ignored live_image, then wl-paste -l within 4 s.
    #[test]
    #[ignore]
    fn live_image_reaches_the_compositor() {
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 172, 214, 255]));
        let png = crate::save::encode(&image, "png", 90).unwrap().bytes;
        std::fs::write(std::env::temp_dir().join("unisic-after-live.png"), &png).unwrap();
        println!("backend: {}", copy_image(png).unwrap());
        std::thread::sleep(std::time::Duration::from_secs(4));
    }

    // As above: wl-paste -l lists image/gif first, then the file and image/png.
    #[test]
    #[ignore]
    fn live_gif_reaches_the_compositor() {
        let image = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 172, 214, 255]));
        let png = crate::save::encode(&image, "png", 90).unwrap().bytes;
        let gif = std::env::temp_dir().join("unisic-after-live.gif");
        image::DynamicImage::ImageRgba8(image).save(&gif).unwrap();
        println!("backend: {}", copy_gif(&gif, png).unwrap());
        std::thread::sleep(std::time::Duration::from_secs(4));
    }

    #[test]
    fn a_dib_is_its_header_then_bottom_up_bgra() {
        let mut image = image::RgbaImage::from_pixel(2, 2, image::Rgba([0, 0, 0, 255]));
        image.put_pixel(0, 0, image::Rgba([10, 20, 30, 40]));
        let dib = dibv5(&image);
        assert_eq!(dib.len(), 124 + 16);
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 124);
        // The top-left pixel is the first of the last row.
        assert_eq!(&dib[124 + 8..124 + 12], &[30, 20, 10, 40]);
    }

    #[test]
    fn file_uri_escapes_what_a_uri_list_cannot_carry() {
        #[cfg(unix)]
        assert_eq!(file_uri(Path::new("/tmp/a b/zażółć#1.png")), "file:///tmp/a%20b/za%C5%BC%C3%B3%C5%82%C4%87%231.png");
        #[cfg(windows)]
        assert_eq!(file_uri(Path::new(r"C:\a b\c.png")), "file:///C:/a%20b/c.png");
    }
}

/// A BITMAPV5HEADER and its BGRA pixels, as CF_DIBV5 carries a picture with alpha.
#[cfg(any(windows, test))]
fn dibv5(image: &image::RgbaImage) -> Vec<u8> {
    let (w, h) = image.dimensions();
    let mut dib = Vec::with_capacity(124 + image.len());
    for v in [124u32, w, h] {
        dib.extend(v.to_le_bytes());
    }
    dib.extend(1u16.to_le_bytes());
    dib.extend(32u16.to_le_bytes());
    // BI_BITFIELDS, image size, resolution, palette; the BGRA masks; LCS_sRGB.
    for v in [3u32, w * h * 4, 0, 0, 0, 0, 0x00FF_0000, 0x0000_FF00, 0x0000_00FF, 0xFF00_0000, 0x7352_4742] {
        dib.extend(v.to_le_bytes());
    }
    // Endpoints and gamma, unused for sRGB.
    dib.extend([0; 48]);
    // LCS_GM_IMAGES, no profile.
    for v in [4u32, 0, 0, 0] {
        dib.extend(v.to_le_bytes());
    }
    // Bottom-up rows: some programs read a top-down DIB upside down.
    for row in image.rows().rev() {
        for p in row {
            dib.extend([p[2], p[1], p[0], p[3]]);
        }
    }
    dib
}

/// What Explorer puts on the clipboard for a copied file: CF_HDROP, with the path as text
/// for a text field.
#[cfg(windows)]
mod windows {
    use std::{os::windows::ffi::OsStrExt, path::Path, ptr::null_mut, thread, time::Duration};
    use windows_sys::Win32::{
        Foundation::{GlobalFree, HGLOBAL},
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
            Ole::{CF_DIBV5, CF_HDROP, CF_UNICODETEXT},
        },
        UI::Shell::DROPFILES,
    };

    pub fn copy_file(path: &Path) -> Result<&'static str, String> {
        let (drop, text) = drop_files(path)?;
        set(&[(CF_HDROP as u32, &drop), (CF_UNICODETEXT as u32, &text)])?;
        Ok("CF_HDROP")
    }

    /// CF_HDROP and the path as text, for `path`.
    fn drop_files(path: &Path) -> Result<(Vec<u8>, Vec<u8>), String> {
        let path = std::path::absolute(path).map_err(|e| e.to_string())?;
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let header = DROPFILES { pFiles: size_of::<DROPFILES>() as u32, pt: Default::default(), fNC: 0, fWide: 1 };
        // SAFETY: DROPFILES is plain integers.
        let mut drop = unsafe { std::slice::from_raw_parts((&raw const header).cast::<u8>(), size_of::<DROPFILES>()) }.to_vec();
        // The list of paths ends with an empty one.
        drop.extend(wide.iter().chain(&[0]).flat_map(|c| c.to_le_bytes()));
        let text: Vec<u8> = wide.iter().flat_map(|c| c.to_le_bytes()).collect();
        Ok((drop, text))
    }

    /// A saved GIF: the "GIF" format browsers and chat paste moving, the file for those
    /// that upload files, and the still for Paint and Office.
    pub fn copy_gif(path: &Path, gif: &[u8], png: &[u8]) -> Result<&'static str, String> {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| e.to_string())?.into_rgba8();
        let (dib, (drop, _)) = (super::dibv5(&image), drop_files(path)?);
        set(&[(registered("GIF"), gif), (CF_HDROP as u32, &drop), (CF_DIBV5 as u32, &dib), (registered("PNG"), png)])?;
        Ok("GIF")
    }

    fn registered(name: &str) -> u32 {
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-terminated name.
        unsafe { RegisterClipboardFormatW(name.as_ptr()) }
    }

    /// Empties the clipboard and puts every (format, bytes) on it, in that order; a
    /// format that failed to register (0) is skipped.
    fn set(entries: &[(u32, &[u8])]) -> Result<(), String> {
        let _open = Open::new()?;
        // SAFETY: the clipboard is open; a handle the system takes is no longer ours.
        unsafe {
            EmptyClipboard();
            for (format, bytes) in entries.iter().filter(|(f, _)| *f != 0) {
                let handle = global(bytes)?;
                if SetClipboardData(*format, handle).is_null() {
                    GlobalFree(handle);
                    return Err(format!("SetClipboardData {format}: {}", std::io::Error::last_os_error()));
                }
            }
        }
        Ok(())
    }

    /// A picture as Windows programs paste one: CF_DIBV5 (the system derives CF_DIB and
    /// CF_BITMAP from it for Paint and Office), and the PNG itself for browsers and chat.
    pub fn copy_png(png: &[u8]) -> Result<&'static str, String> {
        let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| e.to_string())?.into_rgba8();
        set(&[(CF_DIBV5 as u32, &super::dibv5(&image)), (registered("PNG"), png)])?;
        Ok("CF_DIBV5")
    }

    fn global(bytes: &[u8]) -> Result<HGLOBAL, String> {
        // SAFETY: `bytes.len()` bytes allocated, locked, written and unlocked.
        unsafe {
            let handle = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
            let at = GlobalLock(handle);
            if at.is_null() {
                GlobalFree(handle);
                return Err(std::io::Error::last_os_error().to_string());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
            GlobalUnlock(handle);
            Ok(handle)
        }
    }

    /// The clipboard open with no owner window, as arboard opens it, closed on drop.
    struct Open;

    impl Open {
        /// Another program may hold it for a moment.
        fn new() -> Result<Self, String> {
            for _ in 0..10 {
                // SAFETY: no window to own it.
                if unsafe { OpenClipboard(null_mut()) } != 0 {
                    return Ok(Open);
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(format!("OpenClipboard: {}", std::io::Error::last_os_error()))
        }
    }

    impl Drop for Open {
        fn drop(&mut self) {
            // SAFETY: opened by `new`.
            unsafe { CloseClipboard() };
        }
    }
}
