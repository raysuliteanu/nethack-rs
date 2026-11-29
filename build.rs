use std::path::PathBuf;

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
    if std::env::consts::OS == "linux" {
        println!("cargo:rustc-link-lib=dl");
    }
}
