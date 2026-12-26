// The version every part of the app reports. UNISIC_BUILD=<YYYYMMDDHHMM> makes a test
// build of it: "0.9.0-beta-202612220100", which the updater reads as newer than
// "0.9.0-beta" and older than "0.9.0". UNISIC_COMMIT_TIME, in the same form, is what a
// release has instead: its version stays plain and only the updater reads the time. Both
// are UTC.
fn stamp(name: &str) -> String {
    println!("cargo:rerun-if-env-changed={name}");
    let stamp = std::env::var(name).unwrap_or_default();
    assert!(stamp.is_empty() || stamp.len() == 12 && stamp.bytes().all(|b| b.is_ascii_digit()), "{name} must be YYYYMMDDHHMM, not {stamp:?}");
    stamp
}

fn main() {
    let (build, commit) = (stamp("UNISIC_BUILD"), stamp("UNISIC_COMMIT_TIME"));
    let with = |version: &str, stamp: &str| if stamp.is_empty() { version.to_owned() } else { format!("{version}-{stamp}") };
    let version = with(&std::env::var("CARGO_PKG_VERSION").unwrap(), &build);
    // A final version is newer than every build of it without a time.
    let dated = if build.is_empty() && version.contains('-') { with(&version, &commit) } else { version.clone() };
    println!("cargo:rustc-env=UNISIC_BUILD_STAMP={build}");
    println!("cargo:rustc-env=UNISIC_VERSION={version}");
    println!("cargo:rustc-env=UNISIC_VERSION_DATED={dated}");
}
