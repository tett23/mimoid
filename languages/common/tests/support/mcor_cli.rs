//! The command line of the language compilers, for a language whose source is the hexadecimal
//! text of an `.mcor` file. It shows what the command line itself does, without a frontend.

use mimoid::frontend_ir::parse_frontend_core_binary;
use mimoid_lang_common::cli::run_program_compiler_cli;

fn main() {
    run_program_compiler_cli(
        "mcor",
        |sources| {
            let module = |text: &str| {
                let bytes = (0..text.len() / 2)
                    .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16))
                    .collect::<Result<Vec<u8>, _>>()
                    .map_err(|e| e.to_string())?;
                parse_frontend_core_binary(&bytes)
            };
            sources.iter().map(|s| module(s.text.trim())).collect()
        },
        |text| Ok(text.to_owned()),
    )
}
