use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

mod win_icon {
    include!("../build_win_icon.rs");
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../build_win_icon.rs");
    println!("cargo:rerun-if-changed=Cargo.lock");
    println!("cargo:rerun-if-changed=Cargo.toml");
    // Follow both symbolic and detached HEADs, including linked worktrees.
    let mut git_paths = vec!["HEAD".to_owned(), "packed-refs".to_owned()];
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"]) {
        git_paths.push(branch);
    }
    for path in git_paths {
        if let Some(path) = git(&["rev-parse", "--git-path", &path])
            && Path::new(&path).exists()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }

    let commit = git(&["rev-parse", "--short=7", "HEAD"]).unwrap_or_else(|| "unknown".to_owned());
    let version = format!(
        "v{}\n  Status    experimental (may be removed in a future release)\n  Commit    {commit}\n  Platform  {}\n  License   {}",
        env::var("CARGO_PKG_VERSION").unwrap(),
        env::var("TARGET").unwrap(),
        env::var("CARGO_PKG_LICENSE").unwrap(),
    );

    // Match the root CLI: give the Windows main thread 8 MiB of stack instead of the 1 MiB default.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg-bins=/STACK:8388608");
        } else {
            println!("cargo:rustc-link-arg-bins=-Wl,--stack,8388608");
        }
    }
    win_icon::embed_windows_icon(Path::new("../assets/iroh-toolbox.ico"));

    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("version.txt");
    fs::write(output, version.trim_end()).expect("write GUI version metadata");
}
