use std::path::PathBuf;

/// Links the ncurses that C's build links: on macOS, C's hints file prefers
/// Homebrew's or MacPorts' newer one, whose terminal database is newer too.
fn link_ncurses() {
    if std::env::consts::OS == "macos" {
        let homebrew = std::process::Command::new("brew")
            .arg("--prefix")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|output| PathBuf::from(String::from_utf8_lossy(&output.stdout).trim()));
        let homebrew_ncurses = homebrew.map(|prefix| prefix.join("opt/ncurses/lib"));
        if let Some(directory) = homebrew_ncurses.filter(|directory| directory.is_dir()) {
            println!("cargo:rustc-link-search=native={}", directory.display());
        } else if PathBuf::from("/opt/local/lib/libncursesw.dylib").is_file() {
            println!("cargo:rustc-link-search=native=/opt/local/lib");
            println!("cargo:rustc-link-lib=ncursesw");
            return;
        }
    }
    println!("cargo:rustc-link-lib=ncurses");
}

fn main() {
    link_ncurses();
}
