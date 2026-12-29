//! Build script that injects the workspace-wide `OLC_VERSION` from the
//! `OLC_VERSION` environment variable (passed by Meson) or the root `VERSION` file.

use std::path::Path;

fn main() {
    println!("cargo:rerun-if-env-changed=OLC_VERSION");

    let version_from_env = std::env::var("OLC_VERSION")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    let version_from_file = std::env::var("CARGO_MANIFEST_DIR").ok().and_then(|dir| {
        let version_path = Path::new(&dir).join("../../../../VERSION");
        println!("cargo:rerun-if-changed={}", version_path.display());
        std::fs::read_to_string(&version_path)
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    });

    let version = version_from_env
        .or(version_from_file)
        .or_else(|| {
            std::env::var("CARGO_PKG_VERSION")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "0.0.0".to_string());

    println!("cargo:rustc-env=OLC_VERSION={version}");
}
