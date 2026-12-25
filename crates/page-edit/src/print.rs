//! Printing after AppContext::printImage: org.freedesktop.portal.Print's PreparePrint shows
//! the desktop's own dialog and hands back the paper, then Print takes a PDF laid out on it.

use flate2::{Compression, write::ZlibEncoder};
use gpui::{App, AppContext as _};
use image::RgbaImage;
use std::{io::Write, path::Path};
use unisic_i18n::{arg, tr};
use unisic_kit::feedback::show_toast;

/// The page-setup the dialog answers with, in millimetres.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PageSetup {
    pub width: f64,
    pub height: f64,
    /// "landscape" or "reverse-landscape" turn the page.
    pub orientation: String,
    /// Top, bottom, left, right.
    pub margins: [f64; 4],
}

/// printImageRect: the picture at its on-screen size (96 dpi pixels in 72 dpi points),
/// shrunk to `area` when larger, centred in it. `[x, y, w, h]` from the top left.
pub fn image_rect((w, h): (u32, u32), [ax, ay, aw, ah]: [f64; 4]) -> [f64; 4] {
    let (mut w, mut h) = (w as f64 * 0.75, h as f64 * 0.75);
    if w > aw || h > ah {
        let k = (aw / w).min(ah / h);
        (w, h) = (w * k, h * k);
    }
    [ax + (aw - w) / 2., ay + (ah - h) / 2., w, h]
}

/// printPdf: one page of the chosen paper, A4 when there is none, the picture inside the
/// largest margin, or each margin on its own edge when that leaves no room.
pub fn pdf(image: &RgbaImage, setup: &PageSetup) -> Vec<u8> {
    let (mut w, mut h) = if setup.width > 0. && setup.height > 0. { (setup.width, setup.height) } else { (210., 297.) };
    // Paper as portrait, then the orientation on top: backends disagree on whether
    // Width and Height are already turned.
    if w > h {
        (w, h) = (h, w);
    }
    if setup.orientation.ends_with("landscape") {
        (w, h) = (h, w);
    }
    let pt = |mm: f64| mm.max(0.) * 72. / 25.4;
    let (pw, ph) = (pt(w), pt(h));
    let m = pt(setup.margins.iter().copied().fold(0., f64::max));
    let mut area = [m, m, pw - 2. * m, ph - 2. * m];
    if area[2] <= 0. || area[3] <= 0. {
        let [top, bottom, left, right] = setup.margins.map(pt);
        area = [left, top, pw - left - right, ph - top - bottom];
        if area[2] <= 0. || area[3] <= 0. {
            area = [0., 0., pw, ph];
        }
    }
    let [x, y, rw, rh] = image_rect(image.dimensions(), area);

    let deflate = |bytes: &[u8]| {
        let mut z = ZlibEncoder::new(Vec::new(), Compression::fast());
        let _ = z.write_all(bytes);
        z.finish().unwrap_or_default()
    };
    let (iw, ih) = image.dimensions();
    let rgb: Vec<u8> = image.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
    let alpha = image.pixels().any(|p| p[3] < 255).then(|| deflate(&image.pixels().map(|p| p[3]).collect::<Vec<_>>()));
    let picture = |space: &str, data: &[u8], extra: &str| {
        let mut o = format!("<< /Type /XObject /Subtype /Image /Width {iw} /Height {ih} /ColorSpace /{space} /BitsPerComponent 8 /Filter /FlateDecode{extra} /Length {} >>\nstream\n", data.len()).into_bytes();
        o.extend_from_slice(data);
        o.extend_from_slice(b"\nendstream");
        o
    };
    // PDF counts y up from the bottom.
    let draw = format!("q {rw:.3} 0 0 {rh:.3} {x:.3} {:.3} cm /Im0 Do Q", ph - y - rh);
    let mut objects = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /XObject << /Im0 4 0 R >> >> /Contents 5 0 R >>").into_bytes(),
        picture("DeviceRGB", &deflate(&rgb), if alpha.is_some() { " /SMask 6 0 R" } else { "" }),
        format!("<< /Length {} >>\nstream\n{draw}\nendstream", draw.len()).into_bytes(),
    ];
    if let Some(alpha) = alpha {
        objects.push(picture("DeviceGray", &alpha, ""));
    }
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for at in offsets {
        out.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// printImage: the dialog, then the job. Errors come back as an important toast; a
/// cancelled dialog says nothing.
pub fn print(image: RgbaImage, title: String, cx: &mut App) {
    let job = cx.background_spawn(async move { print_blocking(&image, &title) });
    cx.spawn(async move |cx| {
        if let Err(said) = job.await {
            cx.update(|cx| show_toast(cx, said, true));
        }
    })
    .detach();
}

/// App.printFromHistory: the file under its own name.
pub fn print_file(path: &Path, cx: &mut App) {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    match image::open(path) {
        Ok(image) => print(image.to_rgba8(), name, cx),
        Err(_) => show_toast(cx, arg(tr("Can't open %1 to print"), &[&name]), true),
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn print_blocking(_: &RgbaImage, _: &str) -> Result<(), String> {
    Err(tr("Printing is not part of this build yet").into())
}

/// Where the picture lands on a printer page of `page` device pixels at `dpi`, the
/// layout `pdf` uses on the printable area: `[x, y, w, h]` in device pixels.
#[cfg(any(windows, test))]
fn device_rect(image: (u32, u32), page: (i32, i32), dpi: (i32, i32)) -> [i32; 4] {
    let (kx, ky) = (f64::from(dpi.0.max(1)) / 72., f64::from(dpi.1.max(1)) / 72.);
    let [x, y, w, h] = image_rect(image, [0., 0., f64::from(page.0) / kx, f64::from(page.1) / ky]);
    [x * kx, y * ky, w * kx, h * ky].map(|v| v.round() as i32)
}

/// The picture as a bottom-up 32-bit DIB over white paper: GDI printing knows no alpha.
#[cfg(any(windows, test))]
fn on_paper(image: &RgbaImage) -> Vec<u8> {
    let over = |c: u8, a: u8| ((u32::from(c) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8;
    image.rows().rev().flatten().flat_map(|p| [over(p[2], p[3]), over(p[1], p[3]), over(p[0], p[3]), 255]).collect()
}

/// AppContext::printImage on Windows: the system print dialog opened turned the picture's
/// way, then one page through GDI. Blocks for as long as the dialog is up.
#[cfg(windows)]
fn print_blocking(image: &RgbaImage, title: &str) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::GlobalFree,
        Graphics::Gdi::{
            BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DEVMODEW, DIB_RGB_COLORS, DM_ORIENTATION, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT, DeleteDC,
            GetDeviceCaps, HALFTONE, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY, SetStretchBltMode, StretchDIBits, VERTRES,
        },
        Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage},
        System::Memory::{GlobalLock, GlobalUnlock},
        UI::Controls::Dialogs::{
            CommDlgExtendedError, DEVNAMES, PD_NOPAGENUMS, PD_NOSELECTION, PD_RETURNDC, PD_RETURNDEFAULT, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGW,
            PrintDlgW,
        },
        System::Threading::GetCurrentProcessId,
        UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId},
    };
    let (w, h) = (image.width() as i32, image.height() as i32);
    unsafe {
        // The window the command came from owns the dialog. Without an owner Windows opens
        // the dialog behind that window, out of sight.
        let front = GetForegroundWindow();
        let mut process = 0;
        GetWindowThreadProcessId(front, &mut process);
        let owner = if process == GetCurrentProcessId() { GetAncestor(front, GA_ROOTOWNER) } else { std::ptr::null_mut() };
        let mut dialog = PRINTDLGW { lStructSize: size_of::<PRINTDLGW>() as u32, hwndOwner: owner, Flags: PD_RETURNDEFAULT, ..Default::default() };
        if PrintDlgW(&mut dialog) != 0 && !dialog.hDevMode.is_null() {
            let mode = GlobalLock(dialog.hDevMode).cast::<DEVMODEW>();
            if !mode.is_null() {
                (*mode).dmFields |= DM_ORIENTATION;
                (*mode).Anonymous1.Anonymous1.dmOrientation = if w > h { DMORIENT_LANDSCAPE } else { DMORIENT_PORTRAIT } as i16;
                GlobalUnlock(dialog.hDevMode);
            }
        }
        dialog.Flags = PD_RETURNDC | PD_NOSELECTION | PD_NOPAGENUMS | PD_USEDEVMODECOPIESANDCOLLATE;
        let accepted = PrintDlgW(&mut dialog) != 0;
        let refused = CommDlgExtendedError();
        let mut printer = String::new();
        if !dialog.hDevNames.is_null() {
            let names = GlobalLock(dialog.hDevNames).cast::<DEVNAMES>();
            if !names.is_null() {
                let name = names.cast::<u16>().add(usize::from((*names).wDeviceOffset));
                let len = (0..260).take_while(|&i| *name.add(i) != 0).count();
                printer = String::from_utf16_lossy(std::slice::from_raw_parts(name, len));
                GlobalUnlock(dialog.hDevNames);
            }
            GlobalFree(dialog.hDevNames);
        }
        if !dialog.hDevMode.is_null() {
            GlobalFree(dialog.hDevMode);
        }
        if !accepted {
            return if refused == 0 { Ok(()) } else { Err(arg(tr("Printing is not available: %1"), &[&format_args!("error {refused:#06x}")])) };
        }
        let dc = dialog.hDC;
        if dc.is_null() {
            return Err(arg(tr("Printing failed: %1"), &[&printer]));
        }
        let name: Vec<u16> = title.encode_utf16().chain([0]).collect();
        let doc = DOCINFOW { cbSize: size_of::<DOCINFOW>() as i32, lpszDocName: name.as_ptr(), ..Default::default() };
        let mut printed = StartDocW(dc, &doc) > 0;
        if printed {
            let caps = |index: u32| GetDeviceCaps(dc, index as i32);
            let [x, y, rw, rh] = device_rect(image.dimensions(), (caps(HORZRES), caps(VERTRES)), (caps(LOGPIXELSX), caps(LOGPIXELSY)));
            let bits = on_paper(image);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..Default::default() },
                ..Default::default()
            };
            printed = StartPage(dc) > 0 && {
                SetStretchBltMode(dc, HALFTONE);
                StretchDIBits(dc, x, y, rw, rh, 0, 0, w, h, bits.as_ptr().cast(), &info, DIB_RGB_COLORS, SRCCOPY) > 0
            } && EndPage(dc) > 0;
            if printed {
                printed = EndDoc(dc) > 0;
            } else {
                AbortDoc(dc);
            }
        }
        DeleteDC(dc);
        if printed { Ok(()) } else { Err(arg(tr("Printing failed: %1"), &[&printer])) }
    }
}

/// Blocking until both portal requests answer, the dialog's for as long as the user takes.
#[cfg(target_os = "linux")]
fn print_blocking(image: &RgbaImage, title: &str) -> Result<(), String> {
    use std::collections::HashMap;
    use zbus::zvariant::{Fd, OwnedValue, Value};
    const IFACE: Option<&str> = Some("org.freedesktop.portal.Print");

    let bus = zbus::blocking::Connection::session().map_err(|e| arg(tr("Printing is not available: %1"), &[&e]))?;
    let mut page_setup = HashMap::<&str, Value>::new();
    // A hint only: the dialog opens turned the picture's way.
    if image.width() > image.height() {
        page_setup.insert("Orientation", Value::from("landscape"));
    }
    let (code, results) = request(&bus, |options| bus.call_method(DEST, PATH, IFACE, "PreparePrint", &("", title, HashMap::<&str, Value>::new(), &page_setup, options)))
        .map_err(|e| arg(tr("Printing is not available: %1"), &[&e]))?;
    match code {
        0 => {}
        1 => return Ok(()),
        _ => return Err(arg(tr("Printing is not available: %1"), &[&text(&results, "error")])),
    }
    let setup: HashMap<String, OwnedValue> = results.get("page-setup").and_then(|v| v.try_clone().ok()).and_then(|v| v.try_into().ok()).unwrap_or_default();
    let mm = |key: &str| setup.get(key).and_then(|v| v.downcast_ref::<f64>().ok()).unwrap_or(0.);
    let setup = PageSetup {
        width: mm("Width"),
        height: mm("Height"),
        orientation: text(&setup, "Orientation"),
        margins: ["MarginTop", "MarginBottom", "MarginLeft", "MarginRight"].map(mm),
    };
    let token = results.get("token").and_then(|v| v.downcast_ref::<u32>().ok()).unwrap_or(0);
    let unprepared = || tr("Could not prepare the page for printing").to_string();
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("unisic-gpui-print-{}-{}.pdf", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    // A fresh read-only descriptor at offset 0, kept until the portal has read it.
    let done = std::fs::write(&file, pdf(image, &setup)).and_then(|()| std::fs::File::open(&file)).map_err(|_| unprepared()).and_then(|pdf| {
        use std::os::fd::AsFd;
        request(&bus, |mut options| {
            options.insert("token", Value::from(token));
            bus.call_method(DEST, PATH, IFACE, "Print", &("", title, Fd::from(pdf.as_fd()), options))
        })
        .map_err(|e| arg(tr("Printing failed: %1"), &[&e]))
    });
    let _ = std::fs::remove_file(&file);
    match done? {
        (2, results) => Err(arg(tr("Printing failed: %1"), &[&text(&results, "error")])),
        _ => Ok(()),
    }
}

#[cfg(target_os = "linux")]
const DEST: Option<&str> = Some("org.freedesktop.portal.Desktop");
#[cfg(target_os = "linux")]
const PATH: &str = "/org/freedesktop/portal/desktop";

#[cfg(target_os = "linux")]
fn text(map: &std::collections::HashMap<String, zbus::zvariant::OwnedValue>, key: &str) -> String {
    map.get(key).and_then(|v| v.downcast_ref::<&str>().ok()).unwrap_or_default().to_owned()
}

/// One portal call and its Response: the code and the results.
#[cfg(target_os = "linux")]
fn request<'a>(
    bus: &zbus::blocking::Connection,
    call: impl FnOnce(std::collections::HashMap<&'a str, zbus::zvariant::Value<'a>>) -> zbus::Result<zbus::message::Message>,
) -> Result<(u32, std::collections::HashMap<String, zbus::zvariant::OwnedValue>), String> {
    use zbus::{MatchRule, blocking::MessageIterator, message::Type, zvariant::{OwnedObjectPath, Value}};
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let token = format!("unisic_print_{}_{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let sender = bus.unique_name().ok_or("no unique bus name")?.trim_start_matches(':').replace('.', "_");
    let handle = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    // Listen before calling, or a quick portal answers before anyone hears it.
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|b| b.member("Response"))
        .and_then(|b| b.path(handle.as_str()))
        .map_err(|e| e.to_string())?
        .build();
    let mut responses = MessageIterator::for_match_rule(rule, bus, Some(1)).map_err(|e| e.to_string())?;
    let options = std::collections::HashMap::from([("handle_token", Value::from(token)), ("modal", Value::from(true))]);
    let reply = call(options).map_err(|e| e.to_string())?;
    let returned: OwnedObjectPath = reply.body().deserialize().map_err(|e| e.to_string())?;
    if returned.as_str() != handle {
        return Err(format!("the portal answered on {}, not {handle}", returned.as_str()));
    }
    let response = responses.next().ok_or("the bus closed before the portal answered")?.map_err(|e| e.to_string())?;
    response.body().deserialize().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn media_box(pdf: &[u8]) -> (f64, f64) {
        let text = String::from_utf8_lossy(pdf);
        let at = text.find("/MediaBox [0 0 ").unwrap() + 15;
        let mut n = text[at..].split([' ', ']']).map(|n| n.parse::<f64>().unwrap());
        (n.next().unwrap(), n.next().unwrap())
    }

    #[test]
    fn a_printer_page_gets_the_pdf_layout_in_device_pixels_over_white() {
        // 96 px is an inch: 600 dots at 600 dpi, centred on an 8 by 10 inch page.
        assert_eq!(device_rect((96, 96), (4800, 6000), (600, 600)), [2100, 2700, 600, 600]);
        // Wider than the page: shrunk to its width, the height with it.
        assert_eq!(device_rect((1920, 960), (4800, 6000), (600, 600)), [0, 1800, 4800, 2400]);
        let mut image = RgbaImage::from_pixel(1, 2, image::Rgba([10, 20, 30, 255]));
        image.put_pixel(0, 1, image::Rgba([0, 0, 0, 0]));
        assert_eq!(on_paper(&image), [255, 255, 255, 255, 30, 20, 10, 255]);
    }

    #[test]
    fn the_picture_keeps_its_size_or_shrinks_to_the_margins() {
        // AppContext printCheck: on-screen size, centred; a wide one fills the width.
        let a4 = [0., 0., 595.276, 841.89];
        let [x, y, w, h] = image_rect((400, 300), a4);
        assert!((w - 300.).abs() < 0.01 && (h - 225.).abs() < 0.01);
        assert!((x + w / 2. - a4[2] / 2.).abs() < 0.01 && (y + h / 2. - a4[3] / 2.).abs() < 0.01);
        let inner = [28., 28., a4[2] - 56., a4[3] - 56.];
        let [x, y, w, h] = image_rect((4000, 1000), inner);
        assert!((w - inner[2]).abs() < 0.01 && (w / h - 4.).abs() < 0.001 && x >= 27.99 && y >= 27.99);
    }

    #[test]
    fn the_page_follows_the_paper_and_its_orientation() {
        let image = RgbaImage::from_pixel(160, 90, image::Rgba([0, 139, 139, 255]));
        let setup = |w: f64, h: f64, o: &str| PageSetup { width: w, height: h, orientation: o.into(), ..Default::default() };
        for (s, (w, h)) in [
            (PageSetup::default(), (595.3, 841.9)),
            (setup(297., 210., ""), (595.3, 841.9)),
            (setup(210., 297., "landscape"), (841.9, 595.3)),
            (PageSetup { margins: [6.35, 0., 0., 0.], ..setup(279.4, 215.9, "reverse-landscape") }, (792., 612.)),
        ] {
            let pdf = pdf(&image, &s);
            assert!(pdf.starts_with(b"%PDF") && String::from_utf8_lossy(&pdf).contains("/Subtype /Image"));
            let (pw, ph) = media_box(&pdf);
            assert!((pw - w).abs() < 1. && (ph - h).abs() < 1., "{s:?}: {pw} x {ph}");
        }
    }

    #[test]
    fn the_cross_reference_points_at_each_object() {
        let mut image = RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        image.put_pixel(0, 0, image::Rgba([0, 0, 0, 0]));
        let pdf = pdf(&image, &PageSetup::default());
        assert!(pdf.windows(12).any(|w| w == b"/SMask 6 0 R"), "a see-through pixel brings its mask");
        // Offsets are bytes: the streams are binary, so the tail is read as text only.
        let tail = String::from_utf8_lossy(&pdf[pdf.len() - 300..]).into_owned();
        let xref: usize = tail.rsplit("startxref\n").next().unwrap().lines().next().unwrap().parse().unwrap();
        let table = String::from_utf8_lossy(&pdf[xref..]).into_owned();
        assert!(table.starts_with("xref\n0 7\n"));
        for (i, line) in table.lines().skip(3).take(6).enumerate() {
            let at: usize = line[..10].parse().unwrap();
            assert!(pdf[at..].starts_with(format!("{} 0 obj\n", i + 1).as_bytes()));
        }
    }
}
