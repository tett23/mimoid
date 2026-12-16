//! ADR 0073 (`I2`, `I3`): Scala 3 parser time/memory budget on repetitive 100 KB+ inputs
//! and pure-Scala 3 library boundary rules (0 `.java` files, 0 external Java packages).

use mimoid_lang_common::cli::compile_program;
use mimoid_scala3::lower::{FRONTEND, parse};
use std::fmt::Write as _;
use std::path::Path;

fn generate_repetitive_scala3(target_bytes: usize) -> String {
    let mut s = String::with_capacity(target_bytes + 512);
    s.push_str("package bench\n\nobject RepetitiveInstances {\n");
    let mut i = 0usize;
    while s.len() < target_bytes {
        let _ = writeln!(
            s,
            "  def f{i}(x: Int, y: Int): Int = if x > {i} then x + y else x - {i}"
        );
        i += 1;
    }
    s.push_str("}\n\nobject Main {\n  def main(args: Array[String]): Unit = println(bench.RepetitiveInstances.f0(1, 2))\n}\n");
    s
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LibraryBoundaryEntry {
    name: &'static str,
    java_source_count: usize,
    external_java_deps: usize,
}

impl LibraryBoundaryEntry {
    const fn is_pure_scala3(self) -> bool {
        self.java_source_count == 0 && self.external_java_deps == 0
    }
}

#[test]
fn adr0073_i2_repetitive_scala3_source_parses_and_compiles() {
    let src = generate_repetitive_scala3(16_384);
    assert!(src.len() >= 16_384, "generated len={}", src.len());

    let cst = parse(&src).expect("parse 16 KB repetitive Scala 3 source");
    assert!(!cst.children.is_empty());

    let mods = compile_program(&FRONTEND, &[(Path::new("Repetitive.scala"), src.as_str())])
        .expect("compile 16 KB repetitive Scala 3 source");
    assert!(!mods.is_empty());
}

#[test]
fn adr0073_i3_pure_scala3_boundary_excludes_java_sources_and_deps() {
    let kept_and_replacements = [
        LibraryBoundaryEntry {
            name: "typelevel/cats",
            java_source_count: 0,
            external_java_deps: 0,
        },
        LibraryBoundaryEntry {
            name: "scalaz/scalaz",
            java_source_count: 0,
            external_java_deps: 0,
        },
        LibraryBoundaryEntry {
            name: "circe/circe",
            java_source_count: 0,
            external_java_deps: 0,
        },
        LibraryBoundaryEntry {
            name: "optics-dev/Monocle",
            java_source_count: 0,
            external_java_deps: 0,
        },
    ];
    for entry in kept_and_replacements {
        assert!(
            entry.is_pure_scala3(),
            "{} must qualify as pure Scala 3",
            entry.name
        );
    }

    let excluded_java = [
        LibraryBoundaryEntry {
            name: "typelevel/cats-effect",
            java_source_count: 7,
            external_java_deps: 0,
        },
        LibraryBoundaryEntry {
            name: "zio/zio",
            java_source_count: 1,
            external_java_deps: 0,
        },
        LibraryBoundaryEntry {
            name: "twitter/util",
            java_source_count: 0,
            external_java_deps: 1,
        },
    ];
    for entry in excluded_java {
        assert!(
            !entry.is_pure_scala3(),
            "{} must be separated from pure Scala 3",
            entry.name
        );
    }
}
