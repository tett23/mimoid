use std::ffi::OsString;
use std::process;

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    let code = mimoid_link::run_cli(&args);
    if code != 0 {
        process::exit(code);
    }
}
