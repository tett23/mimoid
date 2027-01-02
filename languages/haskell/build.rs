include!("../common/link.rs");
include!("../common/trees.rs");

fn main() {
    if env::var_os("CARGO_FEATURE_PEGHS").is_some() {
        emit_libpeghs_link_flags();
    }
    embed_library_trees("lib");
}
