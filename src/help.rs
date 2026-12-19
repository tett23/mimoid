use mimoid::TargetTriple;
#[cfg(feature = "emet-frontend")]
use mimoid::json::JsonValue;
#[cfg(not(feature = "emet-frontend"))]
#[allow(dead_code)]
#[path = "json.rs"]
mod json;
#[cfg(not(feature = "emet-frontend"))]
use json::JsonValue;
use std::fmt::Write as _;
use std::process;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelpFormat {
    Human,
    Ai,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpAiDocument {
    pub schema_version: &'static str,
    pub command: String,
    pub path: Vec<String>,
    pub about: Option<String>,
    pub usage: String,
    pub args: Vec<HelpAiArg>,
    pub options: Vec<HelpAiOption>,
    pub subcommands: Vec<HelpAiSubcommand>,
    pub examples: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpAiArg {
    pub name: String,
    pub value_name: Option<String>,
    pub required: bool,
    pub multiple: bool,
    pub help: Option<String>,
    pub possible_values: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpAiOption {
    pub long: Option<String>,
    pub short: Option<String>,
    pub value_name: Option<String>,
    pub required: bool,
    pub takes_value: bool,
    pub help: Option<String>,
    pub possible_values: Vec<String>,
    pub env: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelpAiSubcommand {
    pub name: String,
    pub about: Option<String>,
}

struct ArgSpec {
    name: &'static str,
    value_name: Option<&'static str>,
    required: bool,
    multiple: bool,
    help: &'static str,
    possible_values: &'static [&'static str],
}

struct OptionSpec {
    long: Option<&'static str>,
    short: Option<&'static str>,
    value_name: Option<&'static str>,
    required: bool,
    takes_value: bool,
    help: &'static str,
    possible_values: &'static [&'static str],
    env: Option<&'static str>,
}

struct CommandSpec {
    name: &'static str,
    about: &'static str,
    usage: &'static str,
    args: &'static [ArgSpec],
    options: &'static [OptionSpec],
    subcommands: &'static [CommandSpec],
    examples: &'static [&'static str],
}

const HELP_OPTION: OptionSpec = OptionSpec {
    long: Some("help"),
    short: Some("h"),
    value_name: None,
    required: false,
    takes_value: false,
    help: "Print help",
    possible_values: &[],
    env: None,
};

const COMPILE_SPEC: CommandSpec = CommandSpec {
    name: "compile",
    about: "Compile MCore IR, AST, or Emet source to native/WASM output",
    usage: "mimoid compile <input|-> -o <out> [OPTIONS]",
    args: &[ArgSpec {
        name: "input",
        value_name: Some("INPUT"),
        required: true,
        multiple: false,
        help: "Input file path or '-' for stdin",
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: None,
            short: Some("o"),
            value_name: Some("OUT"),
            required: true,
            takes_value: true,
            help: "Output file path",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("input-format"),
            short: None,
            value_name: Some("FORMAT"),
            required: false,
            takes_value: true,
            help: "Input format",
            possible_values: &["auto", "ast", "ast-cbor", "mcore-ir"],
            env: None,
        },
        OptionSpec {
            long: Some("link-mcor"),
            short: None,
            value_name: Some("PATH"),
            required: false,
            takes_value: true,
            help: "Additional .mcor module to link statically (repeatable)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("target"),
            short: None,
            value_name: Some("TRIPLE"),
            required: false,
            takes_value: true,
            help: "Target triple",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("emit"),
            short: None,
            value_name: Some("KIND"),
            required: false,
            takes_value: true,
            help: "Output artifact kind",
            possible_values: &["auto", "exe", "obj", "staticlib", "sharedlib"],
            env: None,
        },
        OptionSpec {
            long: Some("linker"),
            short: None,
            value_name: Some("BACKEND"),
            required: false,
            takes_value: true,
            help: "Native linker backend (default: internal)",
            possible_values: &["internal", "mold"],
            env: None,
        },
        OptionSpec {
            long: Some("link-input"),
            short: None,
            value_name: Some("PATH"),
            required: false,
            takes_value: true,
            help: "Additional .o, .a, .so, .dylib, or .tbd input (repeatable)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: None,
            short: Some("L"),
            value_name: Some("DIR"),
            required: false,
            takes_value: true,
            help: "Add library search directory (repeatable)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: None,
            short: Some("l"),
            value_name: Some("NAME"),
            required: false,
            takes_value: true,
            help: "Link library by name (repeatable)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("gc-sections"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Remove unreachable sections/subsections",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("no-gc-sections"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Keep all input sections",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("icf"),
            short: None,
            value_name: Some("MODE"),
            required: false,
            takes_value: true,
            help: "Identical code folding mode (default: none)",
            possible_values: &["safe", "none"],
            env: None,
        },
        OptionSpec {
            long: Some("link-arg"),
            short: None,
            value_name: Some("ARG"),
            required: false,
            takes_value: true,
            help: "Pass raw argument to mold linker (repeatable)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("mimoid-link"),
            short: None,
            value_name: Some("PATH"),
            required: false,
            takes_value: true,
            help: "Path to mimoid-link binary",
            possible_values: &[],
            env: Some("MIMOID_LINK_BIN"),
        },
        OptionSpec {
            long: Some("source"),
            short: None,
            value_name: Some("FILE"),
            required: false,
            takes_value: true,
            help: "Root Emet source file for import resolution",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("parser"),
            short: None,
            value_name: Some("BIN"),
            required: false,
            takes_value: true,
            help: "Path to emet-parse binary for import resolution",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("dump-mcore"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print MCore IR to stderr",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("dump-mssa"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print mSSA IR to stderr",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("stats"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print optimization statistics to stderr",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("profile"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print compile profile summary to stderr",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("profile-json"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print compile profile JSON to stderr",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("no-tail-call"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Disable tail-call optimization",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("no-opt"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Disable MCore/mSSA optimizations",
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &["mimoid compile input.mcor -o out.exe"],
};

const LINK_SPEC: CommandSpec = CommandSpec {
    name: "link",
    about: "Link multiple .mcor modules into one .mcor archive",
    usage: "mimoid link <in1.mcor> [<in2.mcor> ...] -o <out.mcor|->",
    args: &[ArgSpec {
        name: "inputs",
        value_name: Some("IN.MCOR"),
        required: true,
        multiple: true,
        help: "Input .mcor module files",
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: None,
            short: Some("o"),
            value_name: Some("OUT"),
            required: true,
            takes_value: true,
            help: "Output .mcor file path or '-' for stdout",
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &["mimoid link a.mcor b.mcor -o out.mcor"],
};

const LOWER_EMET_SPEC: CommandSpec = CommandSpec {
    name: "lower-emet",
    about: "Lower Emet AST/CBOR into MCore IR",
    usage: "mimoid lower-emet <input|-> -o <out.mcore|-> [OPTIONS]",
    args: &[ArgSpec {
        name: "input",
        value_name: Some("INPUT"),
        required: true,
        multiple: false,
        help: "Input Emet AST file path or '-' for stdin",
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: None,
            short: Some("o"),
            value_name: Some("OUT"),
            required: true,
            takes_value: true,
            help: "Output .mcore file path or '-' for stdout",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("input-format"),
            short: None,
            value_name: Some("FORMAT"),
            required: false,
            takes_value: true,
            help: "Emet AST input format",
            possible_values: &["ast", "ast-cbor"],
            env: None,
        },
        OptionSpec {
            long: Some("source"),
            short: None,
            value_name: Some("FILE"),
            required: false,
            takes_value: true,
            help: "Root Emet source file for import resolution",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("parser"),
            short: None,
            value_name: Some("BIN"),
            required: false,
            takes_value: true,
            help: "Path to emet-parse binary for import resolution",
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &["mimoid lower-emet input.ast.json -o out.mcore"],
};

const HELP_SPEC: CommandSpec = CommandSpec {
    name: "help",
    about: "Show human-readable or AI-structured help for mimoid commands",
    usage: "mimoid help [<SUBCOMMAND>...] [--human | --ai]",
    args: &[ArgSpec {
        name: "subcommand",
        value_name: Some("SUBCOMMAND"),
        required: false,
        multiple: true,
        help: "Target subcommand path",
        possible_values: &[],
    }],
    options: &[
        OptionSpec {
            long: Some("human"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print human-readable help (default)",
            possible_values: &[],
            env: None,
        },
        OptionSpec {
            long: Some("ai"),
            short: None,
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print machine-readable JSON help",
            possible_values: &[],
            env: None,
        },
        HELP_OPTION,
    ],
    subcommands: &[],
    examples: &[
        "mimoid help",
        "mimoid help compile",
        "mimoid help compile --ai",
    ],
};

const ROOT_SPEC: CommandSpec = CommandSpec {
    name: "mimoid",
    about: "A compiler backend specialized for functional programming languages",
    usage: "mimoid <COMMAND> [OPTIONS]",
    args: &[],
    options: &[
        HELP_OPTION,
        OptionSpec {
            long: Some("version"),
            short: Some("V"),
            value_name: None,
            required: false,
            takes_value: false,
            help: "Print version",
            possible_values: &[],
            env: None,
        },
    ],
    subcommands: &[COMPILE_SPEC, LINK_SPEC, LOWER_EMET_SPEC, HELP_SPEC],
    examples: &[
        "mimoid compile input.mcor -o out.exe",
        "mimoid link a.mcor b.mcor -o out.mcor",
        "mimoid help compile --ai",
    ],
};

fn opt_str_json(s: Option<&str>) -> JsonValue {
    match s {
        Some(v) => JsonValue::Str(v.to_owned()),
        None => JsonValue::Null,
    }
}

fn str_vec_json(items: &[String]) -> JsonValue {
    JsonValue::Array(items.iter().map(|s| JsonValue::Str(s.clone())).collect())
}

fn option_possible_values(opt: &OptionSpec) -> Vec<String> {
    if opt.long == Some("target") {
        TargetTriple::all()
            .iter()
            .map(|t| t.as_str().to_owned())
            .collect()
    } else {
        opt.possible_values
            .iter()
            .map(|s| (*s).to_owned())
            .collect()
    }
}

impl HelpAiDocument {
    fn from_spec(spec: &CommandSpec, path: &[&str]) -> Self {
        Self {
            schema_version: "1",
            command: spec.name.to_owned(),
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            about: Some(spec.about.to_owned()),
            usage: spec.usage.to_owned(),
            args: spec
                .args
                .iter()
                .map(|a| HelpAiArg {
                    name: a.name.to_owned(),
                    value_name: a.value_name.map(str::to_owned),
                    required: a.required,
                    multiple: a.multiple,
                    help: Some(a.help.to_owned()),
                    possible_values: a.possible_values.iter().map(|s| (*s).to_owned()).collect(),
                })
                .collect(),
            options: spec
                .options
                .iter()
                .map(|o| HelpAiOption {
                    long: o.long.map(str::to_owned),
                    short: o.short.map(str::to_owned),
                    value_name: o.value_name.map(str::to_owned),
                    required: o.required,
                    takes_value: o.takes_value,
                    help: Some(o.help.to_owned()),
                    possible_values: option_possible_values(o),
                    env: o.env.map(str::to_owned),
                })
                .collect(),
            subcommands: spec
                .subcommands
                .iter()
                .map(|sub| HelpAiSubcommand {
                    name: sub.name.to_owned(),
                    about: Some(sub.about.to_owned()),
                })
                .collect(),
            examples: spec.examples.iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    fn to_json_value(&self) -> JsonValue {
        let args = JsonValue::Array(
            self.args
                .iter()
                .map(|a| {
                    JsonValue::Object(vec![
                        ("name".to_owned(), JsonValue::Str(a.name.clone())),
                        (
                            "value_name".to_owned(),
                            opt_str_json(a.value_name.as_deref()),
                        ),
                        ("required".to_owned(), JsonValue::Bool(a.required)),
                        ("multiple".to_owned(), JsonValue::Bool(a.multiple)),
                        ("help".to_owned(), opt_str_json(a.help.as_deref())),
                        (
                            "possible_values".to_owned(),
                            str_vec_json(&a.possible_values),
                        ),
                    ])
                })
                .collect(),
        );

        let options = JsonValue::Array(
            self.options
                .iter()
                .map(|o| {
                    JsonValue::Object(vec![
                        ("long".to_owned(), opt_str_json(o.long.as_deref())),
                        ("short".to_owned(), opt_str_json(o.short.as_deref())),
                        (
                            "value_name".to_owned(),
                            opt_str_json(o.value_name.as_deref()),
                        ),
                        ("required".to_owned(), JsonValue::Bool(o.required)),
                        ("takes_value".to_owned(), JsonValue::Bool(o.takes_value)),
                        ("help".to_owned(), opt_str_json(o.help.as_deref())),
                        (
                            "possible_values".to_owned(),
                            str_vec_json(&o.possible_values),
                        ),
                        ("env".to_owned(), opt_str_json(o.env.as_deref())),
                    ])
                })
                .collect(),
        );

        let subcommands = JsonValue::Array(
            self.subcommands
                .iter()
                .map(|s| {
                    JsonValue::Object(vec![
                        ("name".to_owned(), JsonValue::Str(s.name.clone())),
                        ("about".to_owned(), opt_str_json(s.about.as_deref())),
                    ])
                })
                .collect(),
        );

        JsonValue::Object(vec![
            (
                "schema_version".to_owned(),
                JsonValue::Str(self.schema_version.to_owned()),
            ),
            ("command".to_owned(), JsonValue::Str(self.command.clone())),
            ("path".to_owned(), str_vec_json(&self.path)),
            ("about".to_owned(), opt_str_json(self.about.as_deref())),
            ("usage".to_owned(), JsonValue::Str(self.usage.clone())),
            ("args".to_owned(), args),
            ("options".to_owned(), options),
            ("subcommands".to_owned(), subcommands),
            ("examples".to_owned(), str_vec_json(&self.examples)),
        ])
    }
}

fn format_option_label(opt: &OptionSpec) -> String {
    let mut label = String::new();
    match (opt.short, opt.long) {
        (Some(s), Some(l)) => {
            let _ = write!(label, "-{s}, --{l}");
        }
        (Some(s), None) => {
            let _ = write!(label, "-{s}");
        }
        (None, Some(l)) => {
            let _ = write!(label, "--{l}");
        }
        (None, None) => {}
    }
    if opt.takes_value {
        let val = opt.value_name.unwrap_or("VALUE");
        let _ = write!(label, " <{val}>");
    }
    label
}

fn render_human_help(spec: &CommandSpec, path: &[&str]) -> String {
    let mut out = String::new();
    let title = path.join(" ");
    let _ = writeln!(out, "{title} — {}", spec.about);
    let _ = writeln!(out);
    let _ = writeln!(out, "Usage: {}", spec.usage);

    if !spec.subcommands.is_empty() {
        let width = spec
            .subcommands
            .iter()
            .map(|s| s.name.len())
            .max()
            .unwrap_or(0)
            + 2;
        let _ = writeln!(out);
        let _ = writeln!(out, "Commands:");
        for sub in spec.subcommands {
            let _ = writeln!(out, "  {:<width$}{}", sub.name, sub.about);
        }
    }

    if !spec.args.is_empty() {
        let labels: Vec<String> = spec
            .args
            .iter()
            .map(|a| {
                let name = a.value_name.unwrap_or(a.name);
                if a.required {
                    format!("<{name}>")
                } else {
                    format!("[<{name}>]")
                }
            })
            .collect();
        let width = labels.iter().map(String::len).max().unwrap_or(0) + 2;
        let _ = writeln!(out);
        let _ = writeln!(out, "Arguments:");
        for (arg, label) in spec.args.iter().zip(labels.iter()) {
            let _ = writeln!(out, "  {label:<width$}{}", arg.help);
        }
    }

    if !spec.options.is_empty() {
        let labels: Vec<String> = spec.options.iter().map(format_option_label).collect();
        let width = labels.iter().map(String::len).max().unwrap_or(0) + 2;
        let _ = writeln!(out);
        let _ = writeln!(out, "Options:");
        for (opt, label) in spec.options.iter().zip(labels.iter()) {
            let possible_values = option_possible_values(opt);
            if possible_values.is_empty() {
                let _ = writeln!(out, "  {label:<width$}{}", opt.help);
            } else {
                let _ = writeln!(
                    out,
                    "  {label:<width$}{} [possible values: {}]",
                    opt.help,
                    possible_values.join(", ")
                );
            }
        }
    }

    if path.len() == 1 {
        let _ = writeln!(out);
        let _ = writeln!(out, "AI Help:");
        let _ = writeln!(
            out,
            "  Run `mimoid help [<SUBCOMMAND>...] --ai` for machine-readable JSON help."
        );
    } else if !spec.examples.is_empty() {
        let _ = writeln!(out);
        let _ = writeln!(out, "Examples:");
        for ex in spec.examples {
            let _ = writeln!(out, "  {ex}");
        }
    }

    out
}

fn resolve_command<'a>(path: &[String]) -> Result<(&'a CommandSpec, Vec<&'a str>), String> {
    let mut current = &ROOT_SPEC;
    let mut resolved_path = vec![ROOT_SPEC.name];

    for segment in path {
        let Some(next) = current.subcommands.iter().find(|s| s.name == segment) else {
            let attempted = if resolved_path.len() == 1 {
                segment.clone()
            } else {
                format!("{} {segment}", resolved_path.join(" "))
            };
            return Err(format!(
                "mimoid help: unknown subcommand '{segment}' (path: '{attempted}')"
            ));
        };
        current = next;
        resolved_path.push(next.name);
    }

    Ok((current, resolved_path))
}

fn parse_help_args(args: &[String]) -> Result<(Vec<String>, HelpFormat, bool), String> {
    let mut subcommands = Vec::new();
    let mut seen_human = false;
    let mut seen_ai = false;
    let mut self_help = false;

    for arg in args {
        match arg.as_str() {
            "--human" => seen_human = true,
            "--ai" => seen_ai = true,
            "-h" | "--help" => self_help = true,
            other if other.starts_with('-') => {
                return Err(format!("mimoid help: unexpected option '{other}'"));
            }
            sub => subcommands.push(sub.to_owned()),
        }
    }

    if seen_human && seen_ai {
        return Err("mimoid help: --human and --ai cannot be used together".to_owned());
    }

    let format = if seen_ai {
        HelpFormat::Ai
    } else {
        HelpFormat::Human
    };

    Ok((subcommands, format, self_help))
}

pub fn print_root_help() -> ! {
    print!("{}", render_human_help(&ROOT_SPEC, &[ROOT_SPEC.name]));
    process::exit(0);
}

pub fn print_subcommand_help(name: &str) -> ! {
    let path = [name.to_owned()];
    match resolve_command(&path) {
        Ok((spec, resolved)) => {
            print!("{}", render_human_help(spec, &resolved));
            process::exit(0);
        }
        Err(msg) => {
            eprintln!("{msg}");
            process::exit(2);
        }
    }
}

pub fn run_help(args: &[String]) -> ! {
    let (subcommands, format, self_help) = match parse_help_args(args) {
        Ok(parsed) => parsed,
        Err(err) => {
            eprintln!("{err}");
            process::exit(2);
        }
    };

    if self_help {
        print_subcommand_help("help");
    }

    let (spec, resolved_path) = match resolve_command(&subcommands) {
        Ok(found) => found,
        Err(err) => {
            eprintln!("{err}");
            process::exit(2);
        }
    };

    match format {
        HelpFormat::Human => print!("{}", render_human_help(spec, &resolved_path)),
        HelpFormat::Ai => {
            let doc = HelpAiDocument::from_spec(spec, &resolved_path);
            println!("{}", doc.to_json_value().to_json_pretty());
        }
    }
    process::exit(0);
}

#[cfg(test)]
mod tests {
    #[cfg(not(feature = "emet-frontend"))]
    use super::json::parse_json;
    use super::*;
    #[cfg(feature = "emet-frontend")]
    use mimoid::json::parse_json;

    #[test]
    fn ai_document_serializes_all_required_fields() {
        let (spec, path) = resolve_command(&["compile".to_owned()]).expect("compile exists");
        let doc = HelpAiDocument::from_spec(spec, &path);
        let json_str = doc.to_json_value().to_json_pretty();
        let parsed = parse_json(&json_str).expect("must be valid JSON");

        for key in [
            "schema_version",
            "command",
            "path",
            "about",
            "usage",
            "args",
            "options",
            "subcommands",
            "examples",
        ] {
            assert!(parsed.get(key).is_some(), "missing field {key}");
        }
        assert_eq!(
            parsed.get("schema_version").and_then(JsonValue::as_str),
            Some("1")
        );
    }

    #[test]
    fn parse_help_args_rejects_human_and_ai_together() {
        let args = vec!["--human".to_owned(), "--ai".to_owned()];
        assert!(parse_help_args(&args).is_err());
    }
}
