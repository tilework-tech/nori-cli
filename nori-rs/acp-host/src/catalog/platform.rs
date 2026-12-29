//! Which registry platform target this machine is.

use std::path::Path;

/// The registry target for `os` and `arch` (as `std::env::consts` names them)
/// on the system whose files are under `root`, or `None` when the registry
/// format has no such target.
///
/// Nori's own Linux builds are static musl builds, so how Nori was compiled
/// says nothing about the machine's C library. The dynamic loaders do.
pub fn target_for(os: &str, arch: &str, root: &Path) -> Option<String> {
    let os = match os {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "windows",
        _ => return None,
    };
    if !matches!(arch, "x86_64" | "aarch64") {
        return None;
    }
    let libc = if os == "linux" && is_musl(arch, root) {
        "-musl"
    } else {
        ""
    };
    Some(format!("{os}-{arch}{libc}"))
}

/// A glibc machine can also have the musl loader installed, and Alpine can
/// have a shim named like the glibc loader that runs few glibc programs.
fn is_musl(arch: &str, root: &Path) -> bool {
    if root.join("etc/alpine-release").exists() {
        return true;
    }
    let glibc = match arch {
        "aarch64" => ["lib/ld-linux-aarch64.so.1", "lib64/ld-linux-aarch64.so.1"],
        _ => ["lib64/ld-linux-x86-64.so.2", "lib/ld-linux-x86-64.so.2"],
    };
    root.join(format!("lib/ld-musl-{arch}.so.1")).exists()
        && !glibc.iter().any(|loader| root.join(loader).exists())
}
