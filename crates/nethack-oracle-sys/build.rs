use std::path::{Path, PathBuf};

fn main() {
    println!("cargo:rerun-if-env-changed=NETHACK_LIBNH_DIR");
    println!("cargo:rerun-if-env-changed=NETHACK_LUA_DIR");

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // Same lane names as scripts/lane.sh.
    let lane = match std::env::consts::OS {
        "macos" => "macos",
        "linux" => "linux",
        other => panic!("unsupported oracle platform: {other}"),
    };
    let libnh_dir = std::env::var_os("NETHACK_LIBNH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join(format!("reference/build/{lane}-libnh-5.0.0/src")));
    let lua_dir = std::env::var_os("NETHACK_LUA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| root.join("reference/build/lua-5.4.8"));

    for library in [
        libnh_dir.join("libnh.a"),
        libnh_dir.join("hacklib.a"),
        lua_dir.join("liblua.a"),
    ] {
        println!("cargo:rerun-if-changed={}", library.display());
        assert!(
            library.is_file(),
            "{} not found; run `just oracle-lib`",
            library.display()
        );
    }

    // hacklib.a has no `lib` prefix, and macOS ld cannot link a file by
    // name, so link a copy under the usual name.
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    std::fs::copy(libnh_dir.join("hacklib.a"), out_dir.join("libhacklib.a"))
        .expect("copy hacklib.a into OUT_DIR");

    println!("cargo:rustc-link-search=native={}", libnh_dir.display());
    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-search=native={}", lua_dir.display());
    println!("cargo:rustc-link-lib=static=nh");
    println!("cargo:rustc-link-lib=static=hacklib");
    // The same Lua 5.4.8 build that the nethack-rs crate links; libnh needs it
    // too, and its own copy has the same objects (same source and flags).
    println!("cargo:rustc-link-lib=static=lua");
    println!("cargo:rustc-link-lib=ncurses");
    println!("cargo:rustc-link-lib=m");
    match lane {
        // NHUUID uses Foundation on macOS and libuuid on Linux.
        "macos" => println!("cargo:rustc-link-lib=framework=Foundation"),
        _ => {
            println!("cargo:rustc-link-lib=uuid");
            println!("cargo:rustc-link-lib=dl");
        }
    }
}
