// The release feed: what handleCheckReply reads out of GitHub's answer. A release counts
// only when it carries a file to install, and the version is read from that file's name,
// never from the tag. The list of test builds has the shape of one such release and counts
// only when signed.

use serde_json::Value;

use crate::version;

/// Every release file starts with this, as the C++ version's did: its updater looks for
/// these names and installs this app through them.
pub const ASSET_PREFIX: &str = "Unisic-";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub size: u64,
    /// Bare lowercase hex; "" for a file GitHub published no digest for.
    pub sha256: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    /// GitHub's created_at, which is the time of the tagged commit, as a build stamp;
    /// "" where the feed has none.
    pub stamp: String,
    /// The file this platform installs from: the AppImage on Linux, the portable zip on
    /// Windows, the zipped app on macOS. None when the release has files of ours but not that one.
    pub asset: Option<Asset>,
}

impl Release {
    /// The version to compare with a test build's: a prerelease counts as the build of its
    /// commit, so "0.9.0-beta" supersedes the test builds made before it.
    pub fn dated(&self) -> String {
        if self.stamp.is_empty() || !self.version.contains('-') { self.version.clone() } else { format!("{}-{}", self.version, self.stamp) }
    }
}

/// "2026-12-25T18:59:51Z" is "202612251859"; "" for anything else.
fn stamp(created: &str) -> String {
    let digits: String = created.chars().filter(char::is_ascii_digit).collect();
    if digits.len() == 14 && created.ends_with('Z') { digits[..12].to_owned() } else { String::new() }
}

pub const MALFORMED: &str = "malformed release feed";
pub const UNSIGNED: &str = "the list of test builds is not signed by Unisic";

/// The minisign public key of the list of test builds; the script that publishes them
/// holds the secret half. Another key here cuts every installed test build off.
const TEST_KEY: &str = "RWRouZs25boh82GPXQok4j4f7e2ZTxyWcpPIaXk7Bw3/MkI4vKV6svrD";

/// True to the letter, or an error: `signature` is the .minisig file of `body`.
pub fn verify(body: &[u8], signature: &[u8]) -> Result<(), &'static str> {
    let key = minisign_verify::PublicKey::from_base64(TEST_KEY).map_err(|_| UNSIGNED)?;
    let signature = std::str::from_utf8(signature).ok().and_then(|s| minisign_verify::Signature::decode(s).ok()).ok_or(UNSIGNED)?;
    key.verify(body, &signature, false).map_err(|_| UNSIGNED)
}

/// The version in a release file's name: "Unisic-0.2.0-x86_64.AppImage" is "0.2.0",
/// "Unisic-0.2.0-rc1-windows-x86_64.zip" is "0.2.0-rc1", "Unisic-0.2.0-macos-arm64.zip"
/// is "0.2.0". None for any other name,
/// and for one that could not be a plain file name.
pub fn version_of(name: &str) -> Option<&str> {
    let plain = name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'));
    let rest = name.strip_prefix(ASSET_PREFIX).filter(|_| plain)?;
    let end = ["-x86_64", "-windows", "-macos"].iter().filter_map(|tail| rest.find(tail)).min()?;
    Some(&rest[..end]).filter(|v| v.starts_with(|c: char| c.is_ascii_digit()))
}

/// isInstallAsset, for `os` as std::env::consts::OS names it. ".zsync" must not match:
/// it has the same start.
pub fn is_install_asset(name: &str, os: &str) -> bool {
    version_of(name).is_some()
        && match os {
            "windows" => name.ends_with("-windows-x86_64.zip") || name.ends_with("-windows-x86_64-experimental.zip"),
            "macos" => name.ends_with("-macos-arm64.zip"),
            _ => name.ends_with("x86_64.AppImage"),
        }
}

fn asset(a: &Value) -> Asset {
    let text = |key: &str| a[key].as_str().unwrap_or_default().to_owned();
    // The sha256 GitHub computed when the file was uploaded.
    let sha256 = a["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).unwrap_or_default().to_lowercase();
    Asset { name: text("name"), url: text("browser_download_url"), size: a["size"].as_u64().unwrap_or(0), sha256 }
}

fn release(obj: &Value, os: &str) -> Result<Option<Release>, &'static str> {
    if obj["tag_name"].as_str().is_none_or(str::is_empty) {
        return Err(MALFORMED);
    }
    let assets: Vec<Asset> = obj["assets"].as_array().map(|list| list.iter().map(asset).collect()).unwrap_or_default();
    let install = assets.iter().find(|a| is_install_asset(&a.name, os));
    let Some(version) = install.or_else(|| assets.iter().find(|a| version_of(&a.name).is_some())).and_then(|a| version_of(&a.name)) else {
        return Ok(None);
    };
    Ok(Some(Release { version: version.to_owned(), stamp: stamp(obj["created_at"].as_str().unwrap_or_default()), asset: install.cloned() }))
}

/// The release with the highest version that counts: an object (/releases/latest) or an
/// array (/releases), where drafts never count and prereleases only on the beta channel. A
/// later fix of an older version is higher in GitHub's list and hides nothing. Ok(None): nothing to install is published, which is "up to date".
pub fn parse(body: &[u8], beta: bool, os: &str) -> Result<Option<Release>, &'static str> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Array(list)) => {
            let mut newest: Option<Release> = None;
            for obj in list.iter().filter(|r| r["draft"] != true && (beta || r["prerelease"] != true)) {
                if let Some(found) = release(obj, os)?
                    && newest.as_ref().is_none_or(|best| version::is_newer(&found.version, &best.version))
                {
                    newest = Some(found);
                }
            }
            Ok(newest)
        }
        Ok(obj @ Value::Object(_)) => release(&obj, os),
        _ => Err(MALFORMED),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// GitHub's answer for v0.8.11 (2026-12-16), cut to the keys a release and its files have.
    const CPP_ONLY: &str = include_str!("testdata/cpp-only-release.json");

    fn with_asset(name: &str) -> String {
        format!(
            r#"{{"tag_name":"v0.8.11","assets":[{{"name":"notes.txt"}},{{"name":"{name}","size":7,"digest":"sha256:ABCDEF","browser_download_url":"https://github.com/unisic/unisic/releases/download/x/{name}"}}]}}"#
        )
    }

    #[test]
    fn a_release_of_the_cpp_version_is_an_older_one() {
        let files = serde_json::from_str::<Value>(CPP_ONLY).unwrap()["assets"].as_array().unwrap().len();
        assert_eq!(files, 10);
        assert!(CPP_ONLY.contains("Unisic-0.8.11-x86_64.AppImage") && CPP_ONLY.contains("Unisic-0.8.11-windows-x86_64-experimental.zip"));
        for os in ["linux", "windows", "macos"] {
            let found = parse(CPP_ONLY.as_bytes(), false, os).unwrap().unwrap();
            assert_eq!((found.version.as_str(), found.asset.is_some()), ("0.8.11", os != "macos"));
            assert!(!crate::version::is_newer(&found.version, crate::VERSION));
        }
    }

    #[test]
    fn the_version_comes_from_the_file_not_from_the_tag() {
        let body = with_asset("Unisic-0.2.0-x86_64.AppImage");
        let found = parse(body.as_bytes(), false, "linux").unwrap().unwrap();
        assert_eq!(found.version, "0.2.0");
        let asset = found.asset.unwrap();
        assert_eq!((asset.name.as_str(), asset.size, asset.sha256.as_str()), ("Unisic-0.2.0-x86_64.AppImage", 7, "abcdef"));
        assert!(asset.url.ends_with("/Unisic-0.2.0-x86_64.AppImage"));
        // The same release on Windows: it counts, with nothing to install in place.
        assert_eq!(parse(body.as_bytes(), false, "windows"), Ok(Some(Release { version: "0.2.0".into(), ..Default::default() })));
        let zip = with_asset("Unisic-0.2.0-rc1-windows-x86_64-experimental.zip");
        let found = parse(zip.as_bytes(), false, "windows").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.asset.is_some()), ("0.2.0-rc1", true));
        let app = with_asset("Unisic-0.2.0-macos-arm64.zip");
        let found = parse(app.as_bytes(), false, "macos").unwrap().unwrap();
        assert_eq!((found.version.as_str(), found.asset.is_some()), ("0.2.0", true));
        assert_eq!(parse(app.as_bytes(), false, "linux").unwrap().unwrap().asset, None);
    }

    #[test]
    fn a_list_skips_what_does_not_count() {
        let release = |version: &str, flag: &str| {
            format!(r#"{{"tag_name":"v{version}","{flag}":true,"assets":[{{"name":"Unisic-{version}-x86_64.AppImage","size":1,"browser_download_url":"https://x/y"}}]}}"#)
        };
        let list = format!("[{},{},{},{CPP_ONLY}]", release("1.4.0", "draft"), release("1.3.0-rc1", "prerelease"), release("1.2.0", "immutable"));
        assert_eq!(parse(list.as_bytes(), false, "linux").unwrap().unwrap().version, "1.2.0");
        assert_eq!(parse(list.as_bytes(), true, "linux").unwrap().unwrap().version, "1.3.0-rc1");
        assert_eq!(parse(b"[]", true, "linux"), Ok(None));
        // 0.2.1 came out after the prerelease of 0.3.0, so GitHub names it first.
        let list = format!("[{},{},{}]", release("0.2.1", "immutable"), release("0.3.0-beta", "prerelease"), release("0.2.0", "immutable"));
        assert_eq!(parse(list.as_bytes(), true, "linux").unwrap().unwrap().version, "0.3.0-beta");
        assert_eq!(parse(list.as_bytes(), false, "linux").unwrap().unwrap().version, "0.2.1");
    }

    #[test]
    fn a_prerelease_is_dated_by_its_commit_and_a_final_release_never() {
        let dated = |version: &str, created: &str| {
            let body = with_asset(&format!("Unisic-{version}-x86_64.AppImage")).replacen('{', &format!(r#"{{"created_at":"{created}","#), 1);
            parse(body.as_bytes(), true, "linux").unwrap().unwrap().dated()
        };
        assert_eq!(dated("0.9.0-beta", "2026-12-25T18:59:51Z"), "0.9.0-beta-202612251859");
        assert_eq!(dated("0.9.0", "2026-12-25T18:59:51Z"), "0.9.0");
        for odd in ["", "2026-12-25", "2026-12-25T18:59:51+01:00"] {
            assert_eq!(dated("0.9.0-beta", odd), "0.9.0-beta");
        }
    }

    #[test]
    fn what_is_not_a_release_is_malformed() {
        assert_eq!(parse(b"<html>", false, "linux"), Err(MALFORMED));
        assert_eq!(parse(b"\"text\"", false, "linux"), Err(MALFORMED));
        assert_eq!(parse(br#"{"message":"Not Found"}"#, false, "linux"), Err(MALFORMED));
        assert_eq!(parse(br#"[{"assets":[]}]"#, true, "linux"), Err(MALFORMED));
    }

    /// Signed with the real key; its version is older than every build there is.
    pub const SIGNED: &[u8] = include_bytes!("testdata/test-feed.json");
    pub const SIGNATURE: &[u8] = include_bytes!("testdata/test-feed.json.minisig");

    #[test]
    fn the_list_of_test_builds_names_a_stamped_file_for_each_platform() {
        let list = String::from_utf8(SIGNED.to_vec()).unwrap().replace("0.0.1-beta-202601010000", "0.9.0-beta-202612220100");
        // Signed with the names the builds up to 0.9.0-beta had, which are nothing to install now.
        assert_eq!(parse(list.as_bytes(), true, "linux"), Ok(None));
        let list = list.replace("unisic-gpui-", ASSET_PREFIX);
        for (os, name) in [
            ("linux", "Unisic-0.9.0-beta-202612220100-x86_64.AppImage"),
            ("windows", "Unisic-0.9.0-beta-202612220100-windows-x86_64.zip"),
            ("macos", "Unisic-0.9.0-beta-202612220100-macos-arm64.zip"),
        ] {
            assert_eq!((version_of(name), is_install_asset(name, os)), (Some("0.9.0-beta-202612220100"), true));
            let found = parse(list.as_bytes(), true, os).unwrap().unwrap();
            assert_eq!((found.version.as_str(), found.asset.unwrap().name.as_str()), ("0.9.0-beta-202612220100", name));
        }
        let setup = "Unisic-0.9.0-beta-202612220100-windows-x86_64-setup.exe";
        assert_eq!((version_of(setup), is_install_asset(setup, "windows")), (Some("0.9.0-beta-202612220100"), false));
    }

    #[test]
    fn a_list_counts_only_with_its_own_signature_by_the_key_of_the_test_builds() {
        const FOREIGN: &str = "untrusted comment: Unisic test builds\nRURFfgrvJIqp2p4N0Tl8e5XRzPV3R3w88UCKOYuWbOS2lXvXUs4lJJKUJoCuBVwcywllAi90YU113XK257iOgIcjrrjgjU3RyQQ=\ntrusted comment: test\npd+eJ3iGwPJhqnhqGdQVt93heEeJN1Cq4gsh0eKj/z+kWGRq4iQFS+CxI9Vi56JVlpwzbOUG2dkIfeoGDEa1BA==\n";
        assert_eq!(verify(SIGNED, SIGNATURE), Ok(()));
        // The other key's signature is a good one, for that key.
        let other = minisign_verify::Signature::decode(FOREIGN).unwrap();
        assert_eq!(other.trusted_comment(), "test");
        // The comment beside the signature is signed too.
        let text = std::str::from_utf8(SIGNATURE).unwrap();
        let swapped = [text.lines().next().unwrap(), text.lines().nth(1).unwrap(), "trusted comment: other", text.lines().nth(3).unwrap()].join("\n");
        let tampered = String::from_utf8(SIGNED.to_vec()).unwrap().replacen("0.0.1", "9.0.1", 1);
        for (body, signature) in [
            (tampered.as_bytes(), SIGNATURE),
            (SIGNED, FOREIGN.as_bytes()),
            (SIGNED, swapped.as_bytes()),
            (SIGNED, b""),
            (SIGNED, b"<html>404</html>"),
            (SIGNED, &[0xff, 0xfe]),
            (b"", SIGNATURE),
        ] {
            assert_eq!(verify(body, signature), Err(UNSIGNED));
        }
    }

    #[test]
    fn only_a_plain_release_file_name_has_a_version() {
        assert_eq!(version_of("Unisic-0.2.0-x86_64.AppImage"), Some("0.2.0"));
        assert_eq!(version_of("Unisic-0.2.0-windows-x86_64.zip"), Some("0.2.0"));
        for name in [
            "unisic-0.2.0-x86_64.AppImage",
            "unisic-gpui-0.2.0-x86_64.AppImage",
            "Unisic-x86_64.AppImage",
            "Unisic-latest-x86_64.AppImage",
            "Unisic-0.2.0.tar.gz",
            "Unisic-0.2.0/../../x-x86_64.AppImage",
            "Unisic-0.2.0 -x86_64.AppImage",
        ] {
            assert_eq!(version_of(name), None, "{name}");
        }
        assert_eq!(version_of("Unisic-0.2.0-macos-arm64.zip"), Some("0.2.0"));
        assert!(is_install_asset("Unisic-0.2.0-x86_64.AppImage", "linux"));
        assert!(!is_install_asset("Unisic-0.2.0-x86_64.AppImage.zsync", "linux"));
        assert!(!is_install_asset("Unisic-0.2.0-x86_64.AppImage", "windows"));
        assert!(!is_install_asset("Unisic-0.2.0-windows-x86_64-setup.exe", "windows"));
        assert!(is_install_asset("Unisic-0.2.0-macos-arm64.zip", "macos"));
        assert!(!is_install_asset("unisic-0.2.0-macos-arm64.zip", "macos"));
    }
}
