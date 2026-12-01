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

    let cflags = libnh_dir.join("nhrs-cflags.txt");
    for input in [
        libnh_dir.join("libnh.a"),
        libnh_dir.join("hacklib.a"),
        cflags.clone(),
        lua_dir.join("liblua.a"),
    ] {
        println!("cargo:rerun-if-changed={}", input.display());
        assert!(
            input.is_file(),
            "{} not found; run `just oracle-lib`",
            input.display()
        );
    }
    let out_dir = PathBuf::from(std::env::var_os("OUT_DIR").expect("cargo sets OUT_DIR"));
    generate_bindings(&libnh_dir, &cflags, &out_dir);

    // hacklib.a has no `lib` prefix, and macOS ld cannot link a file by
    // name, so link a copy under the usual name.
    std::fs::copy(libnh_dir.join("hacklib.a"), out_dir.join("libhacklib.a"))
        .expect("copy hacklib.a into OUT_DIR");

    // The game data (nhdat and the Lua files) that libnh reads at run time.
    println!(
        "cargo:rustc-env=NHRS_LIBNH_DAT_DIR={}",
        libnh_dir.join("../dat").display()
    );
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

/// Generates bindings for everything declared in NetHack's own headers, as
/// `hack.h` includes them, with the `-D` flags libnh was compiled with.
fn generate_bindings(libnh_dir: &Path, cflags: &Path, out_dir: &Path) {
    let build_dir = libnh_dir
        .join("..")
        .canonicalize()
        .expect("libnh build directory exists");
    let include_dir = build_dir.join("include");
    let defines = std::fs::read_to_string(cflags).expect("read nhrs-cflags.txt");
    println!("cargo:rerun-if-changed={}", include_dir.display());

    let builder = bindgen::Builder::default()
        .header_contents("nhrs-oracle.h", "#include \"hack.h\"\n")
        .clang_arg(format!("-I{}", include_dir.display()))
        .clang_arg(format!("-I{}", build_dir.join("submodules/lua").display()))
        .clang_args(defines.lines())
        .allowlist_file(format!(
            "{}/.*",
            regex_escape(&include_dir.display().to_string())
        ));

    // C globals go in a module of their own, with the `#define` constants
    // (bindgen treats those as variables too): Rust forbids a parameter named
    // like a static or const in scope, and generated helpers have parameters
    // such as `flags` (struct rm) that collide with globals such as `flags`.
    builder
        .clone()
        .blocklist_var(".*")
        .generate()
        .expect("generate libnh bindings")
        .write_to_file(out_dir.join("bindings.rs"))
        .expect("write libnh bindings");
    builder
        .blocklist_function(".*")
        .blocklist_type(".*")
        .allowlist_recursively(false)
        .generate()
        .expect("generate libnh global bindings")
        .write_to_file(out_dir.join("globals.rs"))
        .expect("write libnh global bindings");
}

fn regex_escape(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let escape = !c.is_alphanumeric() && !matches!(c, '/' | '-' | '_');
            escape.then_some('\\').into_iter().chain(Some(c))
        })
        .collect()
}
