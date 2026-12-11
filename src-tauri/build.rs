fn main() {
    tauri_build::build();

    // zvec loads `libzvec_c_api` at runtime and cargo configures no search
    // path for it. This emits the rpath (next to the executable, and a sibling
    // ../lib for the bin/lib deployment layout) and stages the shared library
    // beside the built binary, so both `cargo run` and `cargo test` work
    // without LD_LIBRARY_PATH / DYLD_LIBRARY_PATH.
    zvec_rust_build::configure();
}
