use std::env;
use std::path::{Path, PathBuf};

/// The commit of peg-hs that `scripts/fetch-libpeghs.sh` fetches.
pub const LIBPEGHS_COMMIT: &str = "b4d5179";

fn find_libpeghs_dir(manifest_dir: &Path) -> Option<PathBuf> {
    if let Ok(explicit) = env::var("LIBPEGHS_DIR") {
        let p = PathBuf::from(explicit);
        if p.join("include/peghs.h").is_file() {
            return Some(p);
        }
        panic!(
            "LIBPEGHS_DIR is set to '{}' but include/peghs.h was not found there",
            p.display()
        );
    }

    let candidates = [
        manifest_dir.join("../.libpeghs").join(LIBPEGHS_COMMIT),
        manifest_dir
            .join("../../languages/.libpeghs")
            .join(LIBPEGHS_COMMIT),
    ];
    for cand in candidates {
        if cand.join("include/peghs.h").is_file() {
            return Some(cand.canonicalize().unwrap_or(cand));
        }
    }

    if let Ok(home) = env::var("HOME") {
        let cand = PathBuf::from(home)
            .join(".local/share/libpeghs")
            .join(LIBPEGHS_COMMIT);
        if cand.join("include/peghs.h").is_file() {
            return Some(cand);
        }
    }

    None
}

pub fn emit_libpeghs_link_flags() {
    println!("cargo:rerun-if-env-changed=LIBPEGHS_DIR");
    println!("cargo:rerun-if-env-changed=LIBPEGHS_STATIC");
    println!("cargo:rerun-if-env-changed=HOME");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let libpeghs = find_libpeghs_dir(&manifest_dir).unwrap_or_else(|| {
        panic!(
            "libpeghs {LIBPEGHS_COMMIT} not found. Run 'sh scripts/fetch-libpeghs.sh' from the repository root or set LIBPEGHS_DIR."
        )
    });

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let use_static = env::var("LIBPEGHS_STATIC").is_ok_and(|v| v == "1" || v == "true");

    if use_static {
        let lib_dir = libpeghs.join("lib");
        println!("cargo:rustc-link-search=native={}", lib_dir.display());
        println!("cargo:rustc-link-lib=static=peghs");
        match target_os.as_str() {
            "macos" => {
                println!("cargo:rustc-link-lib=dylib=iconv");
                println!("cargo:rustc-link-lib=dylib=ffi");
            }
            _ => {
                println!("cargo:rustc-link-arg=-no-pie");
                for lib in ["gmp", "m", "rt", "dl", "pthread"] {
                    println!("cargo:rustc-link-lib=dylib={lib}");
                }
            }
        }
    } else {
        let shared_dir = libpeghs.join("lib/shared");
        println!("cargo:rustc-link-search=native={}", shared_dir.display());
        println!("cargo:rustc-link-lib=dylib=peghs");
        println!("cargo:rustc-link-arg=-Wl,-rpath,{}", shared_dir.display());
    }
}
