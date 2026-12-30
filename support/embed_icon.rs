use std::env;
use std::path::PathBuf;
use std::process::Command;

fn find_rc() -> Option<PathBuf> {
    if let Ok(path) = env::var("RC") {
        let path = PathBuf::from(path);
        if path.is_file() {
            return Some(path);
        }
    }
    if let Some(paths) = env::var_os("PATH") {
        for dir in env::split_paths(&paths) {
            let candidate = dir.join("rc.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let roots = [
        env::var_os("WindowsSdkDir").map(PathBuf::from),
        env::var_os("ProgramFiles(x86)")
            .map(|base| PathBuf::from(base).join("Windows Kits").join("10")),
    ];
    for root in roots.into_iter().flatten() {
        let bin = root.join("bin");
        let Ok(entries) = std::fs::read_dir(&bin) else {
            continue;
        };
        let mut versions: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .collect();
        versions.sort();
        versions.reverse();
        for version in versions {
            for arch in ["x64", "x86"] {
                let candidate = version.join(arch).join("rc.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// Embed assets/flighter.ico into the calling binary as icon resource ID 1.
pub fn embed_flighter_icon() {
    println!("cargo:rerun-if-changed=../../assets/flighter.ico");
    println!("cargo:rerun-if-changed=../../assets/flighter.rc");
    println!("cargo:rerun-if-env-changed=RC");
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let assets = manifest.join("../../assets");
    let script = assets.join("flighter.rc");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap_or_default()).join("flighter-icon.res");
    let Some(rc) = find_rc() else {
        println!("cargo:warning=rc.exe not found; FLighter icon resource was not embedded");
        return;
    };
    let status = Command::new(&rc)
        .arg("/nologo")
        .arg("/fo")
        .arg(&out)
        .arg(&script)
        .current_dir(&assets)
        .status();
    match status {
        Ok(status) if status.success() => println!("cargo:rustc-link-arg={}", out.display()),
        Ok(status) => println!("cargo:warning=rc.exe failed ({status}); icon resource was not embedded"),
        Err(error) => println!("cargo:warning=failed to run rc.exe: {error}; icon resource was not embedded"),
    }
}
