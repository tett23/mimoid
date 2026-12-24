//! Runs the preprocessor of mimoid-hs on a source of a package that the base library takes in
//! (ADR 0212), so that the result does not depend on the `cpp` of the machine:
//!
//!     cargo run --example cpp_with_defines -- [-D NAME[=VALUE]]... FILE

use mimoid::TargetTriple;
use mimoid_hs::cpp::preprocess_with_defines;
use std::path::Path;
use std::{env, fs, process};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let mut defines = Vec::new();
    let mut file = None;
    while let Some(arg) = args.next() {
        if arg == "-D" {
            let define = args.next().ok_or("-D needs a name")?;
            let (name, value) = define.split_once('=').unwrap_or((&define, "1"));
            defines.push((name.to_owned(), value.to_owned()));
        } else if file.is_none() && !arg.starts_with('-') {
            file = Some(arg);
        } else {
            eprintln!("usage: cpp_with_defines [-D NAME[=VALUE]]... FILE");
            process::exit(2);
        }
    }
    let file = file.ok_or("no file is given")?;
    let source = fs::read_to_string(&file)?;
    // Any fixed target will do. What is taken in is the same for all of them.
    let target = TargetTriple::X86_64UnknownLinuxGnu;
    let out = preprocess_with_defines(&source, Some(Path::new(&file)), &defines, target)?;
    print!("{out}");
    Ok(())
}
