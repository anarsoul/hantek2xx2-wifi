//! Puts the version with the commit into `FIRMWARE_VERSION`.

use std::path::Path;
use std::process::Command;

fn main() {
    let describe = Command::new("git")
        .args(["describe", "--always", "--dirty", "--exclude", "*"])
        .output();
    let mut version = env!("CARGO_PKG_VERSION").to_owned();
    if let Ok(output) = describe
        && output.status.success()
    {
        version.push('+');
        version.push_str(String::from_utf8_lossy(&output.stdout).trim());
    }
    // The field in the image has 32 bytes, with a zero at the end.
    version.truncate(31);
    println!("cargo:rustc-env=FIRMWARE_VERSION={version}");
    // Changes that are not committed are seen only when something of these,
    // or of the sources, changes.
    for path in [
        ".git/HEAD",
        ".git/index",
        "src",
        "Cargo.toml",
        "build.rs",
        "link.x",
    ] {
        if Path::new(path).exists() {
            println!("cargo:rerun-if-changed={path}");
        }
    }
}
