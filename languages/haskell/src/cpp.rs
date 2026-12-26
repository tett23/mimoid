//! Built-in CPP preprocessor for Haskell sources with `{-# LANGUAGE CPP #-}` (ADR 0068).

use mimoid::TargetTriple;
use mimoid_lang_common::cli::host_target;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
enum MacroDef {
    Object(String),
    Function { params: Vec<String>, body: String },
}

#[derive(Clone, Copy, Debug)]
struct IfFrame {
    parent_active: bool,
    cur_active: bool,
    any_taken: bool,
}

#[derive(Clone, Debug, Default)]
struct CppEnv {
    macros: BTreeMap<String, MacroDef>,
    include_depth: usize,
}

/// The name GHC defines for the operating system of `target` (ADR 0183).
const fn host_os(target: TargetTriple) -> &'static str {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => "wasi_HOST_OS",
        TargetTriple::Aarch64AppleDarwin => "darwin_HOST_OS",
        TargetTriple::Aarch64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxMusl => "linux_HOST_OS",
        TargetTriple::X86_64PcWindowsGnu | TargetTriple::X86_64PcWindowsMsvc => "mingw32_HOST_OS",
    }
}

const fn host_arch(target: TargetTriple) -> &'static str {
    match target {
        TargetTriple::Wasm32UnknownUnknown
        | TargetTriple::Wasm32Wasip1
        | TargetTriple::Wasm32Wasip2 => "wasm32_HOST_ARCH",
        TargetTriple::Aarch64AppleDarwin | TargetTriple::Aarch64UnknownLinuxGnu => {
            "aarch64_HOST_ARCH"
        }
        TargetTriple::X86_64UnknownLinuxGnu
        | TargetTriple::X86_64UnknownLinuxMusl
        | TargetTriple::X86_64PcWindowsGnu
        | TargetTriple::X86_64PcWindowsMsvc => "x86_64_HOST_ARCH",
    }
}

impl CppEnv {
    fn for_target(target: TargetTriple) -> Self {
        let mut macros = BTreeMap::new();
        for (k, v) in [
            ("__GLASGOW_HASKELL__", "910"),
            ("__GLASGOW_HASKELL_PATCHLEVEL1__", "3"),
            ("__STDC__", "1"),
            ("WORD_SIZE_IN_BITS", "64"),
            ("SIZEOF_HSINT", "8"),
            ("SIZEOF_HSWORD", "8"),
            ("SIZEOF_HSDOUBLE", "8"),
            ("SIZEOF_HSFLOAT", "4"),
            ("SIZEOF_HSCHAR", "4"),
            ("SIZEOF_HSPTR", "8"),
            ("SIZEOF_HSFUNPTR", "8"),
            ("SIZEOF_HSSTABLEPTR", "8"),
            ("ALIGNMENT_HSINT", "8"),
            ("ALIGNMENT_HSWORD", "8"),
            ("ALIGNMENT_HSDOUBLE", "8"),
            ("ALIGNMENT_HSFLOAT", "4"),
            ("ALIGNMENT_HSCHAR", "4"),
            ("ALIGNMENT_HSPTR", "8"),
            (host_os(target), "1"),
            (host_arch(target), "1"),
            ("MACHDEPS_H", "1"),
        ] {
            macros.insert(k.to_owned(), MacroDef::Object(v.to_owned()));
        }
        Self {
            macros,
            include_depth: 0,
        }
    }

    /// Sets `__LINE__` and `__FILE__` for a line of a file.
    fn set_position(&mut self, path: Option<&Path>, line: usize) {
        self.macros
            .insert("__LINE__".to_owned(), MacroDef::Object(line.to_string()));
        if let Some(path) = path {
            let name = path.display().to_string();
            let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
            self.macros.insert(
                "__FILE__".to_owned(),
                MacroDef::Object(format!("\"{quoted}\"")),
            );
        }
    }

    fn is_defined(&self, name: &str) -> bool {
        if self.macros.contains_key(name) {
            return true;
        }
        if name == "MIN_VERSION_GLASGOW_HASKELL" {
            return true;
        }
        if let Some(pkg) = name.strip_prefix("MIN_VERSION_") {
            return known_pkg_version(pkg).is_some();
        }
        false
    }

    fn is_function_macro(&self, name: &str) -> bool {
        match self.macros.get(name) {
            Some(MacroDef::Function { .. }) => true,
            Some(MacroDef::Object(_)) => false,
            None => name.starts_with("MIN_VERSION_"),
        }
    }
}

fn known_pkg_version(pkg: &str) -> Option<(i64, i64, i64)> {
    Some(match pkg {
        "base" => (4, 20, 2),
        "ghc_prim" => (0, 12, 0),
        "ghc_bignum" => (1, 3, 0),
        "array" => (0, 5, 8),
        "bytestring" => (0, 12, 2),
        "containers" => (0, 7, 0),
        "deepseq" => (1, 5, 0),
        "text" => (2, 1, 3),
        "template_haskell" => (2, 22, 0),
        "transformers" => (0, 6, 1),
        "mtl" => (2, 3, 1),
        "ghc_boot_th" => (9, 10, 3),
        "time" => (1, 12, 2),
        "filepath" => (1, 5, 4),
        "directory" => (1, 3, 8),
        "unix" => (2, 8, 7),
        "binary" => (0, 8, 9),
        "parsec" => (3, 1, 17),
        "stm" => (2, 5, 3),
        "aeson" => (2, 2, 3),
        "vector" => (0, 13, 2),
        "unordered_containers" => (0, 2, 21),
        "hashable" => (1, 5, 0),
        "primitive" => (0, 9, 1),
        _ => return None,
    })
}

/// Applies CPP preprocessing when the pragmas at the top of `source` turn `CPP` on.
pub fn preprocess(source: &str, source_path: Option<&Path>) -> Result<String, String> {
    if !crate::extensions::pragmas_enable_cpp(source) {
        return Ok(source.to_owned());
    }
    preprocess_with_defines(source, source_path, &[], host_target())
}

/// Applies CPP preprocessing, with `defines` after the names that the target decides
/// (ADR 0189, ADR 0183). Of two definitions of one name, the later one counts.
pub fn preprocess_with_defines(
    source: &str,
    source_path: Option<&Path>,
    defines: &[(String, String)],
    target: TargetTriple,
) -> Result<String, String> {
    let mut env = CppEnv::for_target(target);
    for (name, value) in defines {
        env.macros
            .insert(name.clone(), MacroDef::Object(value.clone()));
    }
    preprocess_with_env(source, source_path, &mut env, false)
}

fn preprocess_with_env(
    source: &str,
    source_path: Option<&Path>,
    env: &mut CppEnv,
    is_header: bool,
) -> Result<String, String> {
    let mut normalized = source.replace("\r\n", "\n");
    if is_header {
        normalized = strip_header_comments(&normalized);
    }
    let raw_lines: Vec<&str> = normalized.split('\n').collect();
    let has_trailing_nl = normalized.ends_with('\n');
    let line_limit = if has_trailing_nl && !raw_lines.is_empty() {
        raw_lines.len() - 1
    } else {
        raw_lines.len()
    };

    let mut out_lines: Vec<String> = Vec::with_capacity(line_limit);
    let mut stack: Vec<IfFrame> = Vec::new();
    let mut comment_depth: usize = 0;
    let mut i = 0usize;

    while i < line_limit {
        let (joined, extra_lines) = join_continuations(&raw_lines[..line_limit], i);
        let active = stack.last().is_none_or(|f| f.cur_active);
        env.set_position(source_path, i + 1);

        if comment_depth == 0
            && let Some(dir) = parse_directive(&joined)
        {
            let mut emitted_header = Vec::new();
            handle_directive(
                dir,
                active,
                &mut stack,
                env,
                source_path,
                &mut emitted_header,
            )?;
            if !is_header {
                if emitted_header.is_empty() {
                    out_lines.push(String::new());
                } else {
                    out_lines.extend(emitted_header);
                }
                for _ in 0..extra_lines {
                    out_lines.push(String::new());
                }
            } else if !emitted_header.is_empty() {
                out_lines.extend(emitted_header);
            }
            i += 1 + extra_lines;
            continue;
        }

        if active {
            // A call may go on over the following lines (ADR 0204).
            let mut text = joined;
            let mut next = i + 1 + extra_lines;
            let (expanded, next_depth) = loop {
                let name = match expand_source(&text, env, comment_depth) {
                    Ok(expansion) => break expansion,
                    Err(ExpandError::Unterminated(name)) if next < line_limit => name,
                    Err(e) => return Err(e.message()),
                };
                let (line, extra) = join_continuations(&raw_lines[..line_limit], next);
                next += 1 + extra;
                if let Some(dir) = parse_directive(&line) {
                    let active = stack.last().is_none_or(|f| f.cur_active);
                    let mut included = Vec::new();
                    handle_directive(dir, active, &mut stack, env, source_path, &mut included)?;
                    if !included.is_empty() {
                        return Err(format!(
                            "CPP error: #include inside the call of the macro '{name}'"
                        ));
                    }
                } else if stack.last().is_none_or(|f| f.cur_active) {
                    text.push('\n');
                    text.push_str(&line);
                }
            };
            comment_depth = next_depth;
            if !is_header {
                out_lines.push(expanded);
                out_lines.extend((i + 1..next).map(|_| String::new()));
            } else if !expanded.trim().is_empty() {
                out_lines.push(expanded);
            }
            i = next;
            continue;
        } else if !is_header {
            out_lines.push(String::new());
            for _ in 0..extra_lines {
                out_lines.push(String::new());
            }
        }
        i += 1 + extra_lines;
    }

    if !stack.is_empty() {
        return Err("CPP error: unterminated #if/#ifdef".to_owned());
    }

    let mut out = out_lines.join("\n");
    if has_trailing_nl && !is_header {
        out.push('\n');
    }
    Ok(out)
}

fn join_continuations(lines: &[&str], start: usize) -> (String, usize) {
    let mut acc = String::new();
    let mut idx = start;
    let mut extra = 0usize;
    loop {
        let line = lines[idx];
        if let Some(stripped) = line.strip_suffix('\\')
            && idx + 1 < lines.len()
        {
            acc.push_str(stripped);
            idx += 1;
            extra += 1;
        } else {
            acc.push_str(line);
            break;
        }
    }
    (acc, extra)
}

fn parse_directive(line: &str) -> Option<&str> {
    let dir = line.trim_start().strip_prefix('#')?;
    // `#-}` ends a pragma.
    (!dir.starts_with("-}")).then_some(dir)
}

fn split_cmd_rest(dir: &str) -> (&str, &str) {
    let t = dir.trim_start();
    match t.find(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
        Some(idx) => (&t[..idx], t[idx..].trim()),
        None => (t, ""),
    }
}

/// Removes the C comments of an included file, which may go over several lines, and keeps the
/// line breaks. The preprocessor of GHC removes them too.
fn strip_header_comments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_str = false;
    let mut i = 0;
    while i < s.len() {
        let rest = &s[i..];
        if !in_str && rest.starts_with("/*") {
            let len = rest[2..].find("*/").map_or(rest.len(), |end| end + 4);
            out.push(' ');
            out.extend(rest[..len].chars().filter(|&c| c == '\n'));
            i += len;
        } else if in_str && rest.starts_with("\\\"") {
            out.push_str("\\\"");
            i += 2;
        } else {
            in_str = !rest.starts_with('\n') && in_str != rest.starts_with('"');
            i = push_char(s, i, &mut out);
        }
    }
    out
}

fn strip_c_comments(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let mut in_str = false;
    while i < bytes.len() {
        if in_str {
            let ch = s[i..].chars().next().unwrap();
            out.push(ch);
            if ch == '\\' && i + 1 < bytes.len() {
                i += ch.len_utf8();
                let next = s[i..].chars().next().unwrap();
                out.push(next);
                i += next.len_utf8();
                continue;
            }
            if ch == '"' {
                in_str = false;
            }
            i += ch.len_utf8();
            continue;
        }
        if bytes[i] == b'"' {
            in_str = true;
            out.push('"');
            i += 1;
            continue;
        }
        if bytes[i..].starts_with(b"/*") {
            if let Some(end) = s[i + 2..].find("*/") {
                out.push(' ');
                i += 2 + end + 2;
                continue;
            }
            break;
        }
        if bytes[i..].starts_with(b"//") {
            break;
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn handle_directive(
    dir: &str,
    active: bool,
    stack: &mut Vec<IfFrame>,
    env: &mut CppEnv,
    source_path: Option<&Path>,
    emitted_header: &mut Vec<String>,
) -> Result<(), String> {
    let clean = strip_c_comments(dir);
    let (cmd, rest) = split_cmd_rest(&clean);
    match cmd {
        "ifdef" | "ifndef" => {
            let name = rest.split_whitespace().next().unwrap_or("");
            let cond = if active {
                let d = env.is_defined(name);
                if cmd == "ifdef" { d } else { !d }
            } else {
                false
            };
            stack.push(IfFrame {
                parent_active: active,
                cur_active: active && cond,
                any_taken: active && cond,
            });
        }
        "if" => {
            let cond = if active { eval_if(rest, env)? } else { false };
            stack.push(IfFrame {
                parent_active: active,
                cur_active: active && cond,
                any_taken: active && cond,
            });
        }
        "elif" => {
            let Some(top) = stack.last_mut() else {
                return Err("CPP error: unexpected #elif".to_owned());
            };
            if top.parent_active && !top.any_taken {
                let cond = eval_if(rest, env)?;
                top.cur_active = cond;
                if cond {
                    top.any_taken = true;
                }
            } else {
                top.cur_active = false;
            }
        }
        "else" => {
            let Some(top) = stack.last_mut() else {
                return Err("CPP error: unexpected #else".to_owned());
            };
            if top.parent_active && !top.any_taken {
                top.cur_active = true;
                top.any_taken = true;
            } else {
                top.cur_active = false;
            }
        }
        "endif" => {
            if stack.pop().is_none() {
                return Err("CPP error: unexpected #endif".to_owned());
            }
        }
        "define" if active => {
            define_macro(rest, env);
        }
        "undef" if active => {
            if let Some(name) = rest.split_whitespace().next() {
                env.macros.remove(name);
            }
        }
        "include" if active => {
            if let Some(target) = parse_include_target(rest)
                && let Some((text, inc_path)) = included_text(&target, source_path)
                && env.include_depth < 32
            {
                env.include_depth += 1;
                let res = preprocess_with_env(&text, inc_path.as_deref(), env, true);
                env.include_depth -= 1;
                let rendered = res?;
                if !rendered.trim().is_empty() {
                    emitted_header.extend(rendered.lines().map(str::to_owned));
                }
            }
        }
        "error" if active => {
            return Err(format!("CPP #error: {rest}"));
        }
        _ => {}
    }
    Ok(())
}

fn parse_include_target(rest: &str) -> Option<String> {
    let t = rest.trim();
    if let Some(after) = t.strip_prefix('"') {
        return after.split('"').next().map(str::to_owned);
    }
    if let Some(after) = t.strip_prefix('<') {
        return after.split('>').next().map(str::to_owned);
    }
    None
}

/// The text of an included file, with its path. The headers of the library are in the binary
/// (ADR 0297).
fn included_text(target: &str, source_path: Option<&Path>) -> Option<(String, Option<PathBuf>)> {
    if let Some(path) = resolve_include(target, source_path) {
        let text = std::fs::read_to_string(&path).ok()?;
        return Some((text, Some(path)));
    }
    (target == "CTypes.h").then(|| (include_str!("../lib/include/CTypes.h").to_owned(), None))
}

fn resolve_include(target: &str, source_path: Option<&Path>) -> Option<PathBuf> {
    let path = source_path?;
    let mut cur = path.parent();
    for _ in 0..5 {
        let Some(dir) = cur else {
            break;
        };
        let direct = dir.join(target);
        if direct.is_file() {
            return Some(direct);
        }
        let inc = dir.join("include").join(target);
        if inc.is_file() {
            return Some(inc);
        }
        cur = dir.parent();
    }
    None
}

fn define_macro(rest: &str, env: &mut CppEnv) {
    let bytes = rest.as_bytes();
    let mut end = 0;
    while end < bytes.len() && is_ident_cont(bytes[end]) {
        end += 1;
    }
    if end == 0 {
        return;
    }
    let name = &rest[..end];
    let after = &rest[end..];
    if let Some(paren_after) = after.strip_prefix('(')
        && let Some(close_idx) = paren_after.find(')')
    {
        let raw_params = &paren_after[..close_idx];
        let params: Vec<String> = raw_params
            .split(',')
            .map(|p| p.trim().to_owned())
            .filter(|p| !p.is_empty())
            .collect();
        let body = paren_after[close_idx + 1..].trim_start().to_owned();
        env.macros
            .insert(name.to_owned(), MacroDef::Function { params, body });
        return;
    }
    let body = after.trim().to_owned();
    env.macros.insert(name.to_owned(), MacroDef::Object(body));
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Why a text could not be expanded.
enum ExpandError {
    /// The text ends inside the arguments of this macro.
    Unterminated(String),
    Invalid(String),
}

impl ExpandError {
    fn message(self) -> String {
        match self {
            ExpandError::Unterminated(name) => {
                format!("CPP error: the call of the macro '{name}' has no closing ')'")
            }
            ExpandError::Invalid(message) => message,
        }
    }
}

/// Where a text comes from. It decides whether a call may have blanks before its `(`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Site {
    /// The program, or an argument in it. `ID (1, 2)` is not a call (ADR 0204).
    Source,
    /// The definition of a macro.
    Body,
    /// The condition of `#if` or `#elif`.
    If,
}

/// Follows a macro name in an argument that is not a call there, so that it does not become
/// one in the definition that the argument goes into.
const NO_CALL: char = '\u{1}';

/// Expands the macros of `text`, which starts at the block comment depth `depth`. Returns the
/// expansion and the depth at its end.
fn expand_source(
    text: &str,
    env: &CppEnv,
    mut depth: usize,
) -> Result<(String, usize), ExpandError> {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if depth == 0 && starts_pragma(&bytes[i..]) {
            // A pragma is not a comment: its macros and the directives in it count, as in GHC.
            out.push_str("{-#");
            i += 3;
        } else if bytes[i..].starts_with(b"{-") {
            depth += 1;
            out.push_str("{-");
            i += 2;
        } else if depth > 0 {
            if bytes[i..].starts_with(b"-}") {
                depth -= 1;
                out.push_str("-}");
                i += 2;
            } else {
                i = push_char(text, i, &mut out);
            }
        } else if starts_line_comment(&bytes[i..]) {
            let end = text[i..].find('\n').map_or(text.len(), |n| i + n);
            out.push_str(&text[i..end]);
            i = end;
        } else {
            i = expand_token(text, i, env, Site::Source, &mut BTreeSet::new(), &mut out)?;
        }
    }
    out.retain(|c| c != NO_CALL);
    Ok((out, depth))
}

fn starts_pragma(bytes: &[u8]) -> bool {
    bytes.strip_prefix(b"{-#").is_some_and(|rest| {
        let word = rest.iter().find(|b| !b.is_ascii_whitespace());
        word.is_none_or(u8::is_ascii_alphabetic)
    })
}

fn starts_line_comment(bytes: &[u8]) -> bool {
    let dashes = bytes.iter().take_while(|&&b| b == b'-').count();
    dashes >= 2 && bytes.get(dashes).is_none_or(|&b| !is_op_char(b))
}

fn is_op_char(b: u8) -> bool {
    b"!#$%&*+./<=>?@\\^|-~:".contains(&b)
}

fn push_char(s: &str, i: usize, out: &mut String) -> usize {
    let ch = s[i..].chars().next().unwrap();
    out.push(ch);
    i + ch.len_utf8()
}

fn expand_tokens(
    s: &str,
    env: &CppEnv,
    site: Site,
    expanding: &mut BTreeSet<String>,
) -> Result<String, ExpandError> {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        i = expand_token(s, i, env, site, expanding, &mut out)?;
    }
    Ok(out)
}

/// Appends the expansion of the token at `i`, and returns where the next token starts.
fn expand_token(
    s: &str,
    i: usize,
    env: &CppEnv,
    site: Site,
    expanding: &mut BTreeSet<String>,
    out: &mut String,
) -> Result<usize, ExpandError> {
    let end = scan_token(s, i);
    let token = &s[i..end];
    // Haskell primed identifier like x' is not a C macro or char literal.
    if !is_ident_start(token.as_bytes()[0]) || token.contains('\'') {
        out.push_str(token);
        return Ok(end);
    }
    if site == Site::If && token == "defined" {
        let next = scan_defined_operand(s, end);
        out.push_str(&s[i..next]);
        return Ok(next);
    }
    if expanding.contains(token) {
        out.push_str(token);
        return Ok(end);
    }
    let mut name = token.to_owned();
    let mut end = end;
    if let Some(MacroDef::Object(body)) = env.macros.get(token) {
        let body_site = if site == Site::If { site } else { Site::Body };
        expanding.insert(token.to_owned());
        let expansion = expand_tokens(body, env, body_site, expanding);
        expanding.remove(token);
        let expansion = expansion?;
        name = trailing_function_macro(&expansion, env, expanding).to_owned();
        out.push_str(&expansion[..expansion.len() - name.len()]);
    }
    // The expansion may end in the name of a macro whose arguments follow the call.
    while env.is_function_macro(&name) {
        let Some((args, next)) = parse_macro_call(s, end, site, &name)? else {
            if site == Site::Source && s[end..].trim_start().starts_with('(') {
                name.push(NO_CALL);
            }
            break;
        };
        let expansion = eval_fn_macro(&name, &args, env, site, expanding)?;
        name = trailing_function_macro(&expansion, env, expanding).to_owned();
        out.push_str(&expansion[..expansion.len() - name.len()]);
        end = next;
    }
    out.push_str(&name);
    Ok(end)
}

/// The name of a function-like macro at the end of `s`, or an empty string.
fn trailing_function_macro<'a>(s: &'a str, env: &CppEnv, expanding: &BTreeSet<String>) -> &'a str {
    let len = s.bytes().rev().take_while(|&b| is_ident_cont(b)).count();
    let name = &s[s.len() - len..];
    if env.is_function_macro(name) && !expanding.contains(name) {
        name
    } else {
        ""
    }
}

/// The end of the string literal, the character literal, the name or the character at `i`.
fn scan_token(s: &str, i: usize) -> usize {
    let bytes = s.as_bytes();
    if bytes[i] == b'"' {
        return scan_string(s, i);
    }
    if is_ident_start(bytes[i]) {
        let is_part = |b: &&u8| is_ident_cont(**b) || **b == b'\'';
        return i + bytes[i..].iter().take_while(is_part).count();
    }
    if bytes[i] == b'\''
        && let Some(len) = scan_char_lit(&s[i..])
    {
        return i + len;
    }
    i + s[i..].chars().next().unwrap().len_utf8()
}

fn scan_string(s: &str, start: usize) -> usize {
    let mut chars = s[start + 1..].char_indices();
    while let Some((at, ch)) = chars.next() {
        match ch {
            '\\' => {
                chars.next();
            }
            '"' => return start + 1 + at + 1,
            // An unterminated literal. The parser reports it.
            '\n' => return start + 1 + at,
            _ => {}
        }
    }
    s.len()
}

/// The end of the operand of `defined`, which starts at `i`.
fn scan_defined_operand(s: &str, i: usize) -> usize {
    let start = i + (s[i..].len() - s[i..].trim_start().len());
    let rest = &s[start..];
    if rest.starts_with('(') {
        rest.find(')').map_or(start, |close| start + close + 1)
    } else {
        start + rest.bytes().take_while(|&b| is_ident_cont(b)).count()
    }
}

fn scan_char_lit(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'\'' {
        return None;
    }
    if bytes[1] == b'\\' {
        // The character after the backslash may be a quote.
        let mut idx = 2 + s[2..].chars().next()?.len_utf8();
        while idx < bytes.len() && bytes[idx] != b'\'' {
            if bytes[idx] == b'\n' {
                return None;
            }
            idx += 1;
        }
        (idx < bytes.len()).then_some(idx + 1)
    } else {
        let ch = s[1..].chars().next()?;
        let after = 1 + ch.len_utf8();
        (after < bytes.len() && bytes[after] == b'\'').then_some(after + 1)
    }
}

/// Reads the arguments of the macro `name`, whose name ends at `after_name` (ADR 0204). Only
/// parentheses nest, and a comma in a comment separates arguments too.
fn parse_macro_call(
    s: &str,
    after_name: usize,
    site: Site,
    name: &str,
) -> Result<Option<(Vec<String>, usize)>, ExpandError> {
    let rest = &s[after_name..];
    let blanks = match site {
        Site::Source => 0,
        Site::Body | Site::If => rest.len() - rest.trim_start().len(),
    };
    if !rest[blanks..].starts_with('(') {
        return Ok(None);
    }
    let argument = |from: usize, to: usize| s[from..to].replace('\n', " ");
    let mut i = after_name + blanks + 1;
    let mut start = i;
    let mut depth = 1usize;
    let mut args = Vec::new();
    while i < s.len() {
        match s.as_bytes()[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    args.push(argument(start, i));
                    return Ok(Some((args, i + 1)));
                }
            }
            b',' if depth == 1 => {
                args.push(argument(start, i));
                start = i + 1;
            }
            _ => {}
        }
        i = scan_token(s, i);
    }
    Err(ExpandError::Unterminated(name.to_owned()))
}

fn eval_fn_macro(
    name: &str,
    args: &[String],
    env: &CppEnv,
    site: Site,
    expanding: &mut BTreeSet<String>,
) -> Result<String, ExpandError> {
    let Some(MacroDef::Function { params, body }) = env.macros.get(name) else {
        return Ok(eval_min_version(name, args, env).to_owned());
    };
    let variadic = params.last().is_some_and(|p| p == "...");
    let given = if params.is_empty() && args == [""] {
        0
    } else {
        args.len()
    };
    let fixed = params.len() - usize::from(variadic);
    if given < fixed || (given > fixed && !variadic) {
        return Err(ExpandError::Invalid(format!(
            "CPP error: the macro '{name}' takes {fixed} arguments, but the call has {given}"
        )));
    }
    let (arg_site, body_site) = match site {
        Site::If => (Site::If, Site::If),
        Site::Source | Site::Body => (Site::Source, Site::Body),
    };
    let mut values = BTreeMap::new();
    for (param, arg) in params[..fixed].iter().zip(args) {
        let value = expand_tokens(arg.trim(), env, arg_site, expanding)?;
        values.insert(param.as_str(), value);
    }
    if variadic {
        let rest = args[fixed.min(args.len())..].join(",");
        let value = expand_tokens(rest.trim(), env, arg_site, expanding)?;
        values.insert("__VA_ARGS__", value);
    }
    let mut text = String::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        let end = scan_token(body, i);
        let token = &body[i..end];
        text.push_str(values.get(token).map_or(token, String::as_str));
        i = end;
    }
    expanding.insert(name.to_owned());
    let expansion = expand_tokens(&text, env, body_site, expanding);
    expanding.remove(name);
    expansion
}

/// The value of a `MIN_VERSION_` macro, which the preprocessor knows without a definition.
fn eval_min_version(name: &str, args: &[String], env: &CppEnv) -> &'static str {
    let vals: Vec<i64> = args
        .iter()
        .map(|a| eval_if_int(a, env).unwrap_or(0))
        .collect();
    let holds = if name == "MIN_VERSION_GLASGOW_HASKELL" {
        let mut required = vals;
        required.resize(4, 0);
        [9, 10, 3, 0].as_slice() >= required.as_slice()
    } else {
        let pkg = name.trim_start_matches("MIN_VERSION_");
        match (known_pkg_version(pkg), vals.as_slice()) {
            (Some(current), &[a, b, c]) => current >= (a, b, c),
            _ => false,
        }
    };
    if holds { "1" } else { "0" }
}

fn eval_if(expr: &str, env: &CppEnv) -> Result<bool, String> {
    Ok(eval_if_int(expr, env)? != 0)
}

fn eval_if_int(expr: &str, env: &CppEnv) -> Result<i64, String> {
    let expanded =
        expand_tokens(expr, env, Site::If, &mut BTreeSet::new()).map_err(ExpandError::message)?;
    let toks = lex_if_tokens(&expanded)?;
    let mut p = IfParser {
        toks: &toks,
        pos: 0,
        env,
    };
    p.parse_or()
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum IfTok {
    Int(i64),
    Ident(String),
    Op(String),
    LParen,
    RParen,
}

fn lex_if_tokens(s: &str) -> Result<Vec<IfTok>, String> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if bytes[i] == b'(' {
            out.push(IfTok::LParen);
            i += 1;
            continue;
        }
        if bytes[i] == b')' {
            out.push(IfTok::RParen);
            i += 1;
            continue;
        }
        if bytes[i].is_ascii_digit() {
            let start = i;
            if bytes[i..].starts_with(b"0x") || bytes[i..].starts_with(b"0X") {
                i += 2;
                while i < bytes.len() && bytes[i].is_ascii_hexdigit() {
                    i += 1;
                }
                let val = i64::from_str_radix(&s[start + 2..i], 16).unwrap_or(0);
                while i < bytes.len() && matches!(bytes[i], b'u' | b'U' | b'l' | b'L') {
                    i += 1;
                }
                out.push(IfTok::Int(val));
            } else if bytes[i] == b'0' && i + 1 < bytes.len() && matches!(bytes[i + 1], b'0'..=b'7')
            {
                while i < bytes.len() && matches!(bytes[i], b'0'..=b'7') {
                    i += 1;
                }
                let val = i64::from_str_radix(&s[start..i], 8).unwrap_or(0);
                while i < bytes.len() && matches!(bytes[i], b'u' | b'U' | b'l' | b'L') {
                    i += 1;
                }
                out.push(IfTok::Int(val));
            } else {
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let val = s[start..i].parse::<i64>().unwrap_or(0);
                while i < bytes.len() && matches!(bytes[i], b'u' | b'U' | b'l' | b'L') {
                    i += 1;
                }
                out.push(IfTok::Int(val));
            }
            continue;
        }
        if is_ident_start(bytes[i]) {
            let start = i;
            while i < bytes.len() && is_ident_cont(bytes[i]) {
                i += 1;
            }
            out.push(IfTok::Ident(s[start..i].to_owned()));
            continue;
        }
        let two = s.get(i..i + 2).unwrap_or("");
        if matches!(two, "||" | "&&" | "==" | "!=" | "<=" | ">=" | "<<" | ">>") {
            out.push(IfTok::Op(two.to_owned()));
            i += 2;
            continue;
        }
        let one = s[i..i + 1].to_owned();
        out.push(IfTok::Op(one));
        i += 1;
    }
    Ok(out)
}

struct IfParser<'a> {
    toks: &'a [IfTok],
    pos: usize,
    env: &'a CppEnv,
}

impl IfParser<'_> {
    fn peek(&self) -> Option<&IfTok> {
        self.toks.get(self.pos)
    }

    fn eat_op(&mut self, op: &str) -> bool {
        if matches!(self.peek(), Some(IfTok::Op(s)) if s == op) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn parse_or(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_and()?;
        while self.eat_op("||") {
            let rhs = self.parse_and()?;
            lhs = i64::from(lhs != 0 || rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_and(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_bitor()?;
        while self.eat_op("&&") {
            let rhs = self.parse_bitor()?;
            lhs = i64::from(lhs != 0 && rhs != 0);
        }
        Ok(lhs)
    }

    fn parse_bitor(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_bitxor()?;
        while self.eat_op("|") {
            let rhs = self.parse_bitxor()?;
            lhs |= rhs;
        }
        Ok(lhs)
    }

    fn parse_bitxor(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_bitand()?;
        while self.eat_op("^") {
            let rhs = self.parse_bitand()?;
            lhs ^= rhs;
        }
        Ok(lhs)
    }

    fn parse_bitand(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_eq()?;
        while self.eat_op("&") {
            let rhs = self.parse_eq()?;
            lhs &= rhs;
        }
        Ok(lhs)
    }

    fn parse_eq(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_cmp()?;
        loop {
            if self.eat_op("==") {
                lhs = i64::from(lhs == self.parse_cmp()?);
            } else if self.eat_op("!=") {
                lhs = i64::from(lhs != self.parse_cmp()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_cmp(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_shift()?;
        loop {
            if self.eat_op("<") {
                lhs = i64::from(lhs < self.parse_shift()?);
            } else if self.eat_op("<=") {
                lhs = i64::from(lhs <= self.parse_shift()?);
            } else if self.eat_op(">") {
                lhs = i64::from(lhs > self.parse_shift()?);
            } else if self.eat_op(">=") {
                lhs = i64::from(lhs >= self.parse_shift()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_shift(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_add()?;
        loop {
            if self.eat_op("<<") {
                let r = self.parse_add()?;
                lhs = lhs.wrapping_shl(r as u32);
            } else if self.eat_op(">>") {
                let r = self.parse_add()?;
                lhs = lhs.wrapping_shr(r as u32);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_add(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_mul()?;
        loop {
            if self.eat_op("+") {
                lhs = lhs.wrapping_add(self.parse_mul()?);
            } else if self.eat_op("-") {
                lhs = lhs.wrapping_sub(self.parse_mul()?);
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_mul(&mut self) -> Result<i64, String> {
        let mut lhs = self.parse_unary()?;
        loop {
            if self.eat_op("*") {
                lhs = lhs.wrapping_mul(self.parse_unary()?);
            } else if self.eat_op("/") {
                let r = self.parse_unary()?;
                lhs = if r == 0 { 0 } else { lhs.wrapping_div(r) };
            } else if self.eat_op("%") {
                let r = self.parse_unary()?;
                lhs = if r == 0 { 0 } else { lhs.wrapping_rem(r) };
            } else {
                break;
            }
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<i64, String> {
        if self.eat_op("!") {
            return Ok(i64::from(self.parse_unary()? == 0));
        }
        if self.eat_op("~") {
            return Ok(!self.parse_unary()?);
        }
        if self.eat_op("-") {
            return Ok(self.parse_unary()?.wrapping_neg());
        }
        if self.eat_op("+") {
            return self.parse_unary();
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<i64, String> {
        match self.peek().cloned() {
            Some(IfTok::Int(n)) => {
                self.pos += 1;
                Ok(n)
            }
            Some(IfTok::Ident(name)) if name == "defined" => {
                self.pos += 1;
                if matches!(self.peek(), Some(IfTok::LParen)) {
                    self.pos += 1;
                    let res = match self.peek().cloned() {
                        Some(IfTok::Ident(id)) => {
                            self.pos += 1;
                            i64::from(self.env.is_defined(&id))
                        }
                        _ => 0,
                    };
                    if matches!(self.peek(), Some(IfTok::RParen)) {
                        self.pos += 1;
                    }
                    Ok(res)
                } else if let Some(IfTok::Ident(id)) = self.peek().cloned() {
                    self.pos += 1;
                    Ok(i64::from(self.env.is_defined(&id)))
                } else {
                    Ok(0)
                }
            }
            Some(IfTok::Ident(_)) => {
                self.pos += 1;
                // Undefined macros evaluate to 0 in #if expressions.
                Ok(0)
            }
            Some(IfTok::LParen) => {
                self.pos += 1;
                let v = self.parse_or()?;
                if matches!(self.peek(), Some(IfTok::RParen)) {
                    self.pos += 1;
                }
                Ok(v)
            }
            _ => Ok(0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adr0068_i1_cpp_preserves_line_count() {
        let src = "{-# LANGUAGE CPP #-}\n#if 0\nfoo\nbar\n#else\nbaz = 1\n#endif\nqux = 2\n";
        let out = preprocess(src, None).unwrap();
        assert_eq!(out.lines().count(), src.lines().count());
        assert_eq!(out.lines().nth(5), Some("baz = 1"));
        assert_eq!(out.lines().nth(7), Some("qux = 2"));
    }

    #[test]
    fn adr0068_i1_cpp_ignores_hash_inside_block_comment_and_string() {
        let src =
            "{-# LANGUAGE CPP #-}\n{- comment\n#error ignored\n-}\ns = \"#if ignored\"\nx = 1\n";
        let out = preprocess(src, None).unwrap();
        assert!(out.contains("x = 1"));
    }
}
