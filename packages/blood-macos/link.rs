// Included by the desktop and service build scripts. Keep developer builds opt-in.
pub fn link_blood() {
    println!("cargo:rerun-if-env-changed=BLOODCODE_LIB_DIR");
    if let Some(path) = std::env::var_os("BLOODCODE_LIB_DIR") {
        let dir = std::path::PathBuf::from(path)
            .canonicalize()
            .expect("Blood library directory");
        let lib = if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
            "libbloodcode_core.a"
        } else {
            "bloodcode_core.lib"
        };
        assert!(dir.join(lib).is_file(), "Missing {lib}");
        println!("cargo:rerun-if-changed={}", dir.join(lib).display());
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
}
