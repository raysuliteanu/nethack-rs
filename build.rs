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
    println!("cargo:rerun-if-env-changed=NETHACK_LUA_DIR");

    let lua_dir = std::env::var_os("NETHACK_LUA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("reference/build/lua-5.4.8")
        });
    let library = lua_dir.join("liblua.a");
    println!("cargo:rerun-if-changed={}", library.display());

    assert!(
        library.is_file(),
        "Lua 5.4.8 library not found at {}; run `just reference-lua`",
        library.display()
    );
    println!("cargo:rustc-link-search=native={}", lua_dir.display());
    println!("cargo:rustc-link-lib=static=lua");
    println!("cargo:rustc-link-lib=m");
    link_ncurses();
    println!("cargo:rustc-env=NETHACK_BUILD_DATE={}", build_date());
    println!("cargo:rerun-if-changed=src");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    for name in ["SHA", "BRANCH", "PREFIX"] {
        println!("cargo:rerun-if-env-changed=NETHACK_GIT_{name}");
    }
    for (name, argument) in [("SHA", "--verify"), ("BRANCH", "--abbrev-ref")] {
        let variable = format!("NETHACK_GIT_{name}");
        if std::env::var_os(&variable).is_none()
            && let Some(head) = describe_head(argument)
        {
            println!("cargo:rustc-env={variable}={head}");
        }
    }
    if std::env::consts::OS == "linux" {
        println!("cargo:rustc-link-lib=dl");
    }
}

/// What `git rev-parse` says of the commit that is being built, if this is a Git
/// repository.
fn describe_head(argument: &str) -> Option<String> {
    let mut git = std::process::Command::new("git");
    let output = git
        .args(["rev-parse", argument, "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    let head = String::from_utf8(output.stdout).ok()?;
    output.status.success().then(|| head.trim_end().to_owned())
}

/// Now, or the time in `SOURCE_DATE_EPOCH`, as C's `__DATE__ __TIME__` has it.
fn build_date() -> String {
    let mut date = std::process::Command::new("date");
    if let Ok(time) = std::env::var("SOURCE_DATE_EPOCH") {
        date.arg("-u");
        if std::env::consts::OS == "macos" {
            date.args(["-r", &time]);
        } else {
            date.arg(format!("-d@{time}"));
        }
    }
    let output = date
        .env("LC_ALL", "C")
        .arg("+%b %e %Y %H:%M:%S")
        .output()
        .expect("`date` runs");
    String::from_utf8(output.stdout)
        .expect("`date` prints ASCII")
        .trim_end()
        .to_owned()
}
