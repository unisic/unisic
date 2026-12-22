// What the History page's buttons do off the UI thread, after AppContext's
// copyImageAs, convertFileTo and exportFilesToZip. Every Err is the toast's text.
use image::RgbaImage;
use unisic_i18n::{arg, tr};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use unisic_after::{save, template};

fn name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The text "File path", "Markdown image" and "HTML image" copy. The two images point at
/// the upload's link; the menu offers them only when there is one.
pub fn copy_as_text(file: &Path, url: &str, format: &str) -> Result<String, String> {
    match format {
        "path" => Ok(file.to_string_lossy().into_owned()),
        "markdown" if !url.is_empty() => Ok(format!("![]({url})")),
        "html" if !url.is_empty() => {
            let escaped = url.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
            Ok(format!("<img src=\"{escaped}\" alt=\"\">"))
        }
        _ => Err(tr("Unknown copy format").into()),
    }
}

/// More than one frame: none of the still formats can hold it.
fn animated(file: &Path) -> bool {
    use image::{AnimationDecoder, ImageFormat, codecs};
    let open = || fs::File::open(file).map(std::io::BufReader::new);
    match (ImageFormat::from_path(file), open()) {
        (Ok(ImageFormat::WebP), Ok(r)) => codecs::webp::WebPDecoder::new(r).is_ok_and(|d| d.has_animation()),
        (Ok(ImageFormat::Png), Ok(r)) => codecs::png::PngDecoder::new(r).is_ok_and(|d| d.is_apng().unwrap_or(false)),
        (Ok(ImageFormat::Gif), Ok(r)) => codecs::gif::GifDecoder::new(r).is_ok_and(|d| d.into_frames().take(2).count() > 1),
        _ => false,
    }
}

/// What `convert` says of a file that is in `format` already.
pub fn already(format: &str) -> String {
    arg(tr("Already a %1 file"), &[&template::extension_for(format).to_uppercase()])
}

/// "Convert to": a second file beside `file` under its own name, in the format the
/// user picked. Ok is the new file and its picture, for its own history entry.
pub fn convert(file: &Path, format: &str, quality: u8) -> Result<(PathBuf, RgbaImage), String> {
    let target = template::extension_for(format);
    if !file.exists() {
        return Err(arg(tr("Can't find %1"), &[&name(file)]));
    }
    let suffix = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    if template::same_format(&suffix, target) {
        return Err(already(format));
    }
    if animated(file) {
        return Err(arg(tr("%1 is animated. Trim it instead"), &[&name(file)]));
    }
    let image = image::open(file).map_err(|_| arg(tr("Can't read %1"), &[&name(file)]))?.into_rgba8();
    let failed = || arg(tr("Couldn't convert %1"), &[&name(file)]);
    let stem = file.file_stem().ok_or_else(failed)?.to_string_lossy();
    let saved = save::save_named(&image, file.parent().ok_or_else(failed)?, &stem, target, quality).map_err(|_| failed())?;
    Ok((saved.path, image))
}

/// Names inside the archive, each once. Case is ignored, because Windows and macOS
/// unpack Shot.png and shot.png onto the same file.
pub fn zip_members(files: &[PathBuf]) -> Vec<(String, PathBuf)> {
    let mut used = HashSet::new();
    files
        .iter()
        .map(|file| {
            let stem = file.file_stem().unwrap_or_default().to_string_lossy();
            let suffix = file.extension().map(|s| s.to_string_lossy());
            let mut member = name(file);
            let mut n = 2;
            while !used.insert(member.to_lowercase()) {
                member = match &suffix {
                    Some(suffix) => format!("{stem}-{n}.{suffix}"),
                    None => format!("{stem}-{n}"),
                };
                n += 1;
            }
            (member, file.clone())
        })
        .collect()
}

/// Writes `files` into a new archive at `dest`; Ok is the toast's text.
pub fn export_zip(files: &[PathBuf], dest: &Path) -> Result<String, String> {
    export_zip_with(files, dest, archive)
}

fn export_zip_with(
    files: &[PathBuf],
    dest: &Path,
    run_archiver: impl FnOnce(&[(String, PathBuf)], &Path, &Path) -> Result<std::process::Output, String>,
) -> Result<String, String> {
    let real: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
    if real.is_empty() {
        return Err(tr("None of the selected captures are saved on disk.").into());
    }
    let mut dest = dest.to_path_buf();
    if !dest.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        dest.as_mut_os_string().push(".zip");
    }
    let members = zip_members(&real);
    let temp_root = std::env::temp_dir();
    fs::create_dir_all(&temp_root).map_err(|e| arg(tr("Could not create a temporary folder: %1"), &[&e]))?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let pid = std::process::id();
    // Each export gets its own staging folder and temporary archive beside `dest`, so
    // concurrent exports do not collide and nothing existing is removed on failure.
    let (staging, tmp) = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let staging = temp_root.join(format!("unisic-zip-{pid}-{n}"));
        // Must end in .zip: Info-ZIP appends .zip otherwise, and bsdtar -a picks the format off it.
        let tmp = dest.with_extension(format!("{pid}-{n}.tmp.zip"));
        if tmp.exists() {
            continue;
        }
        match fs::create_dir(&staging) {
            Ok(()) => break (staging, tmp),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(arg(tr("Could not create a temporary folder: %1"), &[&e])),
        }
    };
    let tmp_abs = std::path::absolute(&tmp).unwrap_or_else(|_| tmp.clone());
    let ran = run_archiver(&members, &staging, &tmp_abs);
    let _ = fs::remove_dir_all(&staging);
    let out = match ran {
        Ok(out) => out,
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            return Err(e);
        }
    };
    if out.status.success() && tmp.exists() {
        fs::rename(&tmp, &dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            arg(tr("Export failed: %1"), &[&e])
        })?;
        return Ok(arg(tr("Exported %1 captures to %2"), &[&members.len(), &dest.display()]));
    }
    let _ = fs::remove_file(&tmp);
    let said = String::from_utf8_lossy(&out.stderr).trim().to_string();
    Err(arg(tr("Export failed: %1"), &[&if said.is_empty() { arg(tr("zip exited with code %1"), &[&out.status.code().unwrap_or(-1)]) } else { said }]))
}

// No zip library is linked: Info-ZIP, as the original on Linux.
#[cfg(unix)]
fn archive(members: &[(String, PathBuf)], staging: &Path, dest: &Path) -> Result<std::process::Output, String> {
    let mut zip = Command::new("zip");
    // Without -y zip follows each link and stores the file under the staged name.
    zip.current_dir(staging).arg("-j").arg("-q").arg(dest);
    for (member, file) in members {
        std::os::unix::fs::symlink(file, staging.join(member)).map_err(|e| arg(tr("Could not create a temporary folder: %1"), &[&e]))?;
        // "./" so a name that starts with a dash is a path and not a flag.
        zip.arg(format!("./{member}"));
    }
    zip.output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => tr("The “zip” program is not installed - install it and try again.").to_string(),
        _ => tr("Could not run the “zip” program.").to_string(),
    })
}

// shortcut: the bsdtar every Windows 10 ships writes the zip (-a picks the format off
// the name), the original has its own writer there; untested on Windows.
#[cfg(not(unix))]
fn archive(members: &[(String, PathBuf)], staging: &Path, dest: &Path) -> Result<std::process::Output, String> {
    let mut tar = Command::new("tar");
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut tar, 0x0800_0000);
    tar.arg("-a").arg("-cf").arg(dest).arg("-C").arg(staging).arg("--");
    for (member, file) in members {
        let staged = staging.join(member);
        fs::hard_link(file, &staged).or_else(|_| fs::copy(file, &staged).map(drop)).map_err(|e| arg(tr("Could not create a temporary folder: %1"), &[&e]))?;
        // "./" also shields "-C" and "@archive" after "--" in bsdtar.
        if member.starts_with(['-', '@']) {
            tar.arg(format!("./{member}"));
        } else {
            tar.arg(member);
        }
    }
    tar.output().map_err(|_| tr("Could not run the “zip” program.").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_as_images_need_the_link_and_escape_it() {
        let path = if cfg!(windows) { r"C:\tmp\a b.png" } else { "/tmp/a b.png" };
        let file = Path::new(path);
        assert_eq!(copy_as_text(file, "", "path").unwrap(), path);
        assert!(copy_as_text(file, "", "markdown").is_err(), "no link, no image to point at");
        assert_eq!(copy_as_text(file, "https://x.y/a.png", "markdown").unwrap(), "![](https://x.y/a.png)");
        assert_eq!(copy_as_text(file, "https://x.y/?a=1&b=2", "html").unwrap(), "<img src=\"https://x.y/?a=1&amp;b=2\" alt=\"\">");
        assert!(copy_as_text(file, "", "nope").is_err());
    }

    #[test]
    fn zip_members_never_share_a_name() {
        let files = ["/a/Shot.png", "/b/shot.png", "/c/Shot.png", "/d/noext", "/e/noext"].map(PathBuf::from);
        let names: Vec<String> = zip_members(&files).into_iter().map(|m| m.0).collect();
        assert_eq!(names, ["Shot.png", "shot-2.png", "Shot-3.png", "noext", "noext-2"]);
    }

    #[test]
    fn convert_writes_beside_the_original_and_refuses_its_own_format() {
        let dir = std::env::temp_dir().join(format!("unisic-convert-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("shot.png");
        RgbaImage::from_pixel(4, 3, image::Rgba([10, 20, 30, 255])).save(&src).unwrap();
        assert_eq!(convert(&src, "png", 90).unwrap_err(), "Already a PNG file");
        let (out, image) = convert(&src, "jpg", 90).unwrap();
        assert_eq!((out.clone(), image.dimensions()), (dir.join("shot.jpg"), (4, 3)));
        // A second run does not overwrite the first.
        assert_eq!(convert(&src, "jpeg", 90).unwrap().0, dir.join("shot-1.jpg"));
        assert_eq!(convert(&dir.join("gone.png"), "jpg", 90).unwrap_err(), "Can't find gone.png");
        #[cfg(unix)]
        if Command::new("zip").arg("-v").output().is_ok() {
            let said = export_zip(&[src.clone(), out], &dir.join("all")).unwrap();
            assert_eq!(said, format!("Exported 2 captures to {}", dir.join("all.zip").display()));
            assert!(fs::metadata(dir.join("all.zip")).unwrap().len() > 100);
        }
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn export_zip_keeps_existing_file_on_error_and_uses_unique_staging_folders() {
        let dir = std::env::temp_dir().join(format!("unisic-zip-atomic-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("shot.png");
        fs::write(&src, b"png").unwrap();
        let dest = dir.join("existing.zip");
        fs::write(&dest, b"keep me").unwrap();

        let err = export_zip_with(std::slice::from_ref(&src), &dest, |_, staging, tmp| {
            assert!(staging.is_dir());
            assert_ne!(tmp, dest);
            assert!(tmp.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")));
            // A second export of the same size gets its own staging folder and temp file.
            let nested = export_zip_with(std::slice::from_ref(&src), &dest, |_, inner_staging, inner_tmp| {
                assert_ne!(inner_staging, staging);
                assert_ne!(inner_tmp, tmp);
                fs::write(inner_tmp, b"partial").unwrap();
                Err("archiver missing".into())
            });
            assert_eq!(nested.unwrap_err(), "archiver missing");
            fs::write(tmp, b"partial").unwrap();
            Err("archiver missing".into())
        });
        assert_eq!(err.unwrap_err(), "archiver missing");
        assert_eq!(fs::read(&dest).unwrap(), b"keep me");
        let leftovers: Vec<_> = fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains(".tmp.zip")).collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        // On success the temporary archive replaces the destination atomically.
        let ok = export_zip_with(std::slice::from_ref(&src), &dest, |_, _, tmp| {
            fs::write(tmp, b"new zip").unwrap();
            Ok(std::process::Output { status: std::process::ExitStatus::default(), stdout: Vec::new(), stderr: Vec::new() })
        });
        assert!(ok.is_ok(), "{ok:?}");
        assert_eq!(fs::read(&dest).unwrap(), b"new zip");
        fs::remove_dir_all(&dir).unwrap();
    }
}
