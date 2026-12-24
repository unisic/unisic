use std::path::Path;

fn main() {
    println!("cargo::rerun-if-changed=resources/unisic.rc");
    println!("cargo::rerun-if-changed=resources/unisic.ico");
    println!("cargo::rerun-if-changed=assets");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(version_rc(), embed_resource::NONE).manifest_required().unwrap();
    }
    embed_assets();
}

// resources/unisic.rc with the icon's absolute path and the crate version filled in.
fn version_rc() -> std::path::PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let version = env!("CARGO_PKG_VERSION");
    // FILEVERSION takes four numbers: 0.9.0-beta is 0,9,0,0.
    let numbers = [env!("CARGO_PKG_VERSION_MAJOR"), env!("CARGO_PKG_VERSION_MINOR"), env!("CARGO_PKG_VERSION_PATCH"), "0"].join(",");
    let icon = root.join("resources/unisic.ico").to_str().unwrap().replace('\\', "/");
    let rc = std::fs::read_to_string(root.join("resources/unisic.rc")).unwrap();
    let rc = rc.replace("@ICON@", &icon).replace("@VERSION_NUMBERS@", &numbers).replace("@VERSION@", version);
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("unisic.rc");
    std::fs::write(&out, rc).unwrap();
    out
}

// Every SVG and PNG under assets/ goes into the binary as a sorted (path, bytes) table, so the
// AssetSource works wherever the executable is copied.
fn embed_assets() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut files: Vec<_> = files.into_iter().map(|p| (p.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/"), p)).collect();
    files.sort();
    let mut out = String::from("&[\n");
    for (rel, path) in &files {
        out += &format!("    ({rel:?}, include_bytes!({:?}).as_slice()),\n", path.to_str().unwrap());
    }
    out += "]\n";
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("assets.rs"), out).unwrap();
}

fn walk(dir: &Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            walk(&path, files);
        } else if path.extension().is_some_and(|e| e == "svg" || e == "png") {
            files.push(path);
        }
    }
}
