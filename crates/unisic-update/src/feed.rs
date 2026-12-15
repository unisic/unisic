// The release feed: what handleCheckReply reads out of GitHub's answer. The repo's
// releases also hold the C++ Unisic, so a release counts only when it carries a file of
// this port, and the version is read from that file's name, never from the tag.

use serde_json::Value;

/// Every release file of this port starts with this; the C++ app's start with "Unisic-"
/// or "unisic-<version>" and are never offered or installed.
pub const ASSET_PREFIX: &str = "unisic-gpui-";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Bare lowercase hex; "" for a file GitHub published no digest for.
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    /// The file this platform installs from: the AppImage on Linux, the portable zip on
    /// Windows. None when the release has files of the port but not that one.
    pub asset: Option<Asset>,
}

pub const MALFORMED: &str = "malformed release feed";

/// The version in a port file's name: "unisic-gpui-0.2.0-x86_64.AppImage" is "0.2.0",
/// "unisic-gpui-0.2.0-rc1-windows-x86_64.zip" is "0.2.0-rc1". None for any other name,
/// and for one that could not be a plain file name.
pub fn version_of(name: &str) -> Option<&str> {
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    let rest = name.strip_prefix(ASSET_PREFIX).filter(|_| plain)?;
    let end = ["-x86_64", "-windows"].iter().filter_map(|tail| rest.find(tail)).min()?;
    Some(&rest[..end]).filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// isInstallAsset. ".zsync" must not match: it has the same start.
pub fn is_install_asset(name: &str, windows: bool) -> bool {
    version_of(name).is_some()
        && if windows { name.ends_with("-windows-x86_64.zip") || name.ends_with("-windows-x86_64-experimental.zip") } else { name.ends_with("x86_64.AppImage") }
}

fn asset(a: &Value) -> Asset {
    let text = |key: &str| a[key].as_str().unwrap_or_default().to_owned();
    // The sha256 GitHub computed when the file was uploaded.
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_lowercase();
    Asset { name: text("name"), url: text("browser_download_url"), size: a["size"].as_u64().unwrap_or(0), sha256 }
}

fn release(obj: &Value, windows: bool) -> Result<Option<Release>, &'static str> {
    if obj["tag_name"].as_str().is_none_or(str::is_empty) {
        return Err(MALFORMED);
    }
    let assets: Vec<Asset> = obj["assets"].as_array().map(|list| list.iter().map(asset).collect()).unwrap_or_default();
    let install = assets.iter().find(|a| is_install_asset(&a.name, windows));
    let Some(version) = install.or_else(|| assets.iter().find(|a| version_of(&a.name).is_some())).and_then(|a| version_of(&a.name)) else {
        return Ok(None);
    };
    Ok(Some(Release { version: version.to_owned(), asset: install.cloned() }))
}

/// The newest release that counts: an object (/releases/latest) or an array, newest
/// first (/releases), where drafts never count and prereleases only on the beta
/// channel. Ok(None): nothing of this port is published, which is "up to date".
pub fn parse(body: &[u8], beta: bool, windows: bool) -> Result<Option<Release>, &'static str> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Array(list)) => {
            for obj in list.iter().filter(|r| r["draft"] != true && (beta || r["prerelease"] != true)) {
                if let Some(found) = release(obj, windows)? {
                    return Ok(Some(found));
                }
            }
            Ok(None)
        }
        Ok(obj @ Value::Object(_)) => release(&obj, windows),
        _ => Err(MALFORMED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GitHub's answer for v0.8.11 (2026-12-16), cut to the keys a release and its files have.
    const CPP_ONLY: &str = include_str!("testdata/cpp-only-release.json");

    fn with_asset(name: &str) -> String {
        let extra = format!(
            r#"{{"name":"{name}","size":7,"digest":"sha256:ABCDEF","browser_download_url":"https://github.com/unisic/unisic/releases/download/x/{name}"}},"#
        );
        CPP_ONLY.replacen("\"assets\": [", &format!("\"assets\": [{extra}"), 1)
    }

    #[test]
    fn a_release_with_only_the_cpp_apps_files_is_no_update() {
        let files = serde_json::from_str::<Value>(CPP_ONLY).unwrap()["assets"].as_array().unwrap().len();
        assert_eq!(files, 10);
        assert!(CPP_ONLY.contains("Unisic-0.8.11-x86_64.AppImage") && CPP_ONLY.contains("Unisic-0.8.11-windows-x86_64-experimental.zip"));
        for windows in [false, true] {
            assert_eq!(parse(CPP_ONLY.as_bytes(), false, windows), Ok(None));
            assert_eq!(parse(format!("[{CPP_ONLY}]").as_bytes(), true, windows), Ok(None));
        }
    }

    #[test]
    fn the_version_comes_from_the_ports_file_not_from_the_tag() {
        let body = with_asset("unisic-gpui-0.2.0-x86_64.AppImage");
        let found = parse(body.as_bytes(), false, false).unwrap().unwrap();
        assert_eq!(found.version, "0.2.0");
        let asset = found.asset.unwrap();
        assert_eq!((asset.name.as_str(), asset.size, asset.sha256.as_str()), ("unisic-gpui-0.2.0-x86_64.AppImage", 7, "abcdef"));
        assert!(asset.url.ends_with("/unisic-gpui-0.2.0-x86_64.AppImage"));
        // The same release on Windows: it counts, with nothing to install in place.
        assert_eq!(parse(body.as_bytes(), false, true), Ok(Some(Release { version: "0.2.0".into(), asset: None })));
        let zip = with_asset("unisic-gpui-0.2.0-rc1-windows-x86_64-experimental.zip");
        let found = parse(zip.as_bytes(), false, true).unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.asset.is_some()), ("0.2.0-rc1", true));
    }

    #[test]
    fn a_list_skips_what_does_not_count() {
        let port = |version: &str, flag: &str| {
            format!(r#"{{"tag_name":"gpui-{version}","{flag}":true,"assets":[{{"name":"unisic-gpui-{version}-x86_64.AppImage","size":1,"browser_download_url":"https://x/y"}}]}}"#)
        };
        let list = format!("[{},{},{CPP_ONLY},{}]", port("0.4.0", "draft"), port("0.3.0-rc1", "prerelease"), port("0.2.0", "immutable"));
        assert_eq!(parse(list.as_bytes(), false, false).unwrap().unwrap().version, "0.2.0");
        assert_eq!(parse(list.as_bytes(), true, false).unwrap().unwrap().version, "0.3.0-rc1");
        assert_eq!(parse(b"[]", true, false), Ok(None));
    }

    #[test]
    fn what_is_not_a_release_is_malformed() {
        assert_eq!(parse(b"<html>", false, false), Err(MALFORMED));
        assert_eq!(parse(b"\"text\"", false, false), Err(MALFORMED));
        assert_eq!(parse(br#"{"message":"Not Found"}"#, false, false), Err(MALFORMED));
        assert_eq!(parse(br#"[{"assets":[]}]"#, true, false), Err(MALFORMED));
    }

    #[test]
    fn only_a_plain_port_file_name_has_a_version() {
        assert_eq!(version_of("unisic-gpui-0.2.0-x86_64.AppImage"), Some("0.2.0"));
        assert_eq!(version_of("unisic-gpui-0.2.0-windows-x86_64.zip"), Some("0.2.0"));
        for name in [
            "Unisic-0.8.11-x86_64.AppImage",
            "unisic-0.8.11-x86_64.tar.gz",
            "unisic-gpui-x86_64.AppImage",
            "unisic-gpui-latest-x86_64.AppImage",
            "unisic-gpui-0.2.0.tar.gz",
            "unisic-gpui-0.2.0/../../x-x86_64.AppImage",
            "unisic-gpui-0.2.0 -x86_64.AppImage",
        ] {
            assert_eq!(version_of(name), None, "{name}");
        }
        assert!(is_install_asset("unisic-gpui-0.2.0-x86_64.AppImage", false));
        assert!(!is_install_asset("unisic-gpui-0.2.0-x86_64.AppImage.zsync", false));
        assert!(!is_install_asset("unisic-gpui-0.2.0-x86_64.AppImage", true));
        assert!(!is_install_asset("unisic-gpui-0.2.0-windows-x86_64-setup.exe", true));
    }
}
