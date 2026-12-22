// The version every part of the app reports. UNISIC_BUILD=<YYYYMMDDHHMM> makes a test
// build of it: "0.9.0-beta-202612220100", which the updater reads as newer than
// "0.9.0-beta" and older than "0.9.0".
fn main() {
    println!("cargo:rerun-if-env-changed=UNISIC_BUILD");
    let build = std::env::var("UNISIC_BUILD").unwrap_or_default();
    assert!(build.is_empty() || build.len() == 12 && build.bytes().all(|b| b.is_ascii_digit()), "UNISIC_BUILD must be YYYYMMDDHHMM, not {build:?}");
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    println!("cargo:rustc-env=UNISIC_BUILD_STAMP={build}");
    println!("cargo:rustc-env=UNISIC_VERSION={version}{}{build}", if build.is_empty() { "" } else { "-" });
}
