include!("../common/link.rs");
include!("../common/trees.rs");

fn main() {
    emit_libpeghs_link_flags();
    embed_library_trees("trees");
}
