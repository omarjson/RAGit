fn main() {
    tauri_build::build();

    // Copy the zvec shared library next to the binary so it resolves at runtime.
    // zvec-rust-sys with `bundled` downloads a prebuilt library to:
    //   <target>/<profile>/build/zvec-rust-sys-<hash>/out/zvec-prebuilt/
    //
    // On Windows: zvec_c_api.dll
    // On Linux:   libzvec_c_api.so
    // On macOS:   libzvec_c_api.dylib
    //
    // The profile directory is derived from OUT_DIR, which cargo always sets, so the
    // copy lands next to the executable whatever the target/workspace layout is.
    // (CARGO_MANIFEST_DIR/../target is wrong for this package: it builds into
    // src-tauri/target.)
    let lib_name = if cfg!(windows) {
        "zvec_c_api.dll"
    } else if cfg!(target_os = "linux") {
        "libzvec_c_api.so"
    } else if cfg!(target_os = "macos") {
        "libzvec_c_api.dylib"
    } else {
        return;
    };

    let out_dir = match std::env::var("OUT_DIR") {
        Ok(dir) => dir,
        Err(_) => return,
    };
    // OUT_DIR = <target>/<profile>/build/<pkg>-<hash>/out
    let profile_dir = match std::path::Path::new(&out_dir).ancestors().nth(3) {
        Some(dir) => dir.to_path_buf(),
        None => return,
    };

    let dest = profile_dir.join(lib_name);
    if dest.exists() {
        return;
    }

    // Search every profile's build directory for the prebuilt library, so a debug
    // build can reuse a library compiled for release and vice versa.
    if let Some(target_dir) = profile_dir.parent() {
        if let Ok(entries) = std::fs::read_dir(target_dir) {
            for profile_entry in entries.flatten() {
                let build_dir = profile_entry.path().join("build");
                if let Ok(build_entries) = std::fs::read_dir(&build_dir) {
                    for entry in build_entries.flatten() {
                        let name = entry.file_name();
                        if name.to_string_lossy().contains("zvec-rust-sys") {
                            let src = entry.path().join("out").join("zvec-prebuilt").join(lib_name);
                            if src.exists() {
                                if std::fs::copy(&src, &dest).is_ok() {
                                    println!("cargo:warning=zvec library copied to {}", dest.display());
                                    return;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    println!("cargo:warning=zvec library NOT found — ensure zvec-rust-sys is compiled for this profile");
}
