include!("link.rs");

fn main() {
    if std::env::var_os("CARGO_FEATURE_PEGHS").is_some() {
        emit_libpeghs_link_flags();
    }
    println!("cargo:rustc-env=LIBPEGHS_COMMIT={LIBPEGHS_COMMIT}");
}
