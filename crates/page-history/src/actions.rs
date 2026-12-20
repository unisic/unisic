// What the History page's buttons do off the UI thread, after AppContext's
// copyImageAs, convertFileTo and exportFilesToZip. Every Err is the toast's text.
use image::RgbaImage;
use unisic_i18n::{arg, tr};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use unisic_after::{clipboard::file_uri, save, template};

fn name(file: &Path) -> String {
    file.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The text "File path", "Markdown image" and "HTML image" copy. The upload's link
/// when there is one, else a file URI, which keeps spaces and non-ASCII names intact.
pub fn copy_as_text(file: &Path, url: &str, format: &str) -> Result<String, String> {
    if format == "path" {
        return Ok(file.to_string_lossy().into_owned());
    }
    let target = if url.is_empty() { file_uri(file) } else { url.to_string() };
    match format {
        "markdown" => Ok(format!("![]({target})")),
        "html" => {
            let escaped = target.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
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
    let real: Vec<PathBuf> = files.iter().filter(|f| f.exists()).cloned().collect();
    if real.is_empty() {
        return Err(tr("None of the selected captures are saved on disk.").into());
    }
    let mut dest = dest.to_path_buf();
    if !dest.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip")) {
        dest.as_mut_os_string().push(".zip");
    }
    let members = zip_members(&real);
    // The members are staged under their archive names, so two files of one name both fit.
    let staging = std::env::temp_dir().join(format!("unisic-zip-{}-{}", std::process::id(), members.len()));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging).map_err(|e| arg(tr("Could not create a temporary folder: %1"), &[&e]))?;
    // The archiver appends to an existing archive; this is a fresh one.
    let _ = fs::remove_file(&dest);
    let ran = archive(&members, &staging, &dest);
    let _ = fs::remove_dir_all(&staging);
    let out = ran?;
    if out.status.success() && dest.exists() {
        return Ok(arg(tr("Exported %1 captures to %2"), &[&members.len(), &dest.display()]));
    }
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
    tar.arg("-a").arg("-cf").arg(dest).arg("-C").arg(staging);
    for (member, file) in members {
        let staged = staging.join(member);
        fs::hard_link(file, &staged).or_else(|_| fs::copy(file, &staged).map(drop)).map_err(|e| arg(tr("Could not create a temporary folder: %1"), &[&e]))?;
        tar.arg(member);
    }
    tar.output().map_err(|_| tr("Could not run the “zip” program.").to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_as_prefers_the_link_and_escapes_the_rest() {
        // Windows paths start at a drive, which the URI keeps after a third slash.
        let (path, uri) = if cfg!(windows) { (r"C:\tmp\a b.png", "file:///C:/tmp/a%20b.png") } else { ("/tmp/a b.png", "file:///tmp/a%20b.png") };
        let file = Path::new(path);
        assert_eq!(copy_as_text(file, "", "path").unwrap(), path);
        assert_eq!(copy_as_text(file, "", "markdown").unwrap(), format!("![]({uri})"));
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
}
