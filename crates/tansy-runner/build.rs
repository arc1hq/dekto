//! Reserve the renderer's main-thread stack on PE executables.
fn main() {
    // MSVC /STACK:reserve and GNU PE --stack reserve are documented linker options.
    // GNU Rust targets invoke the compiler driver, hence the -Wl forwarding prefix.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
            println!("cargo:rustc-link-arg=/STACK:8388608");
        } else {
            println!("cargo:rustc-link-arg=-Wl,--stack,8388608");
        }
    }
}
