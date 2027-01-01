//! Static metadata discovery for pinned Dream cram tests (root ADR 0461, part 1).
//!
//! This module inspects `test/cram/dune` and the surrounding pinned source tree without
//! executing Dune, Bash, Node.js, or any example binary. It emits metadata only and
//! never records test completion or launch approval.
//!
//! Live broker join/wait ownership, cleanup ordering, and loopback policy enforcement
//! (ADR 0461 invariants I2-I4 / tests A2-A3) are out of scope here and require
//! `root ADR 0462` and a live isolated guest broker.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(crate) const DREAM_REVISION: &str = "e701552727dfb7952cbfffae891ea1ad94726afc";
pub(crate) const DREAM_CRAM_DUNE: &str = "test/cram/dune";
const EXTERNAL_COMMANDS: &[&str] = &["bash", "node"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum BinaryProvider {
    /// Relative path inside the pinned source root to the declared example binary target.
    ExampleBinary(String),
    /// External command name to be resolved against the pinned toolchain in a later stage.
    ExternalCommand(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DreamCramMetadata {
    pub(crate) revision: String,
    pub(crate) definition: String,
    /// Relative paths (from source root) to `.t` files, sorted in raw byte order.
    pub(crate) tests: Vec<String>,
    pub(crate) shell: String,
    pub(crate) setup_scripts: Vec<String>,
    pub(crate) aux_files: Vec<String>,
    /// Binary name (as referenced by `%{bin:...}`) mapped to its unique provider.
    pub(crate) binaries: BTreeMap<String, BinaryProvider>,
}

impl DreamCramMetadata {
    /// Emit static metadata records only; never emits pass or launch-approval states.
    pub(crate) fn to_records(&self) -> Vec<(&'static str, String)> {
        let mut records = vec![
            ("revision", self.revision.clone()),
            ("definition", self.definition.clone()),
            ("shell", self.shell.clone()),
        ];
        records.extend(
            self.setup_scripts
                .iter()
                .map(|path| ("setup-script", path.clone())),
        );
        records.extend(
            self.aux_files
                .iter()
                .map(|path| ("aux-file", path.clone())),
        );
        records.extend(self.tests.iter().map(|path| ("test", path.clone())));
        records.extend(self.binaries.iter().map(|(name, provider)| match provider {
            BinaryProvider::ExampleBinary(path) => ("example-binary", format!("{name}\t{path}")),
            BinaryProvider::ExternalCommand(cmd) => ("external-command", format!("{name}\t{cmd}")),
        }));
        records.push(("execution", "not-run".into()));
        records
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Sexp {
    Atom(String),
    List(Vec<Sexp>),
}

impl Sexp {
    fn as_atom(&self, context: &str) -> Result<&str, String> {
        match self {
            Self::Atom(value) => Ok(value.as_str()),
            Self::List(_) => Err(format!("unsupported nested form in {context}")),
        }
    }

    fn as_list(&self, context: &str) -> Result<&[Sexp], String> {
        match self {
            Self::List(items) => Ok(items.as_slice()),
            Self::Atom(value) => Err(format!("expected list in {context}, got atom {value}")),
        }
    }
}

fn parse_sexps(input: &str) -> Result<Vec<Sexp>, String> {
    fn skip_ws_and_comments(input: &str, mut pos: usize) -> usize {
        let bytes = input.as_bytes();
        while pos < bytes.len() {
            if bytes[pos].is_ascii_whitespace() {
                pos += 1;
            } else if bytes[pos] == b';' {
                while pos < bytes.len() && bytes[pos] != b'\n' {
                    pos += 1;
                }
            } else {
                break;
            }
        }
        pos
    }

    fn parse_quoted(input: &str, start: usize) -> Result<(String, usize), String> {
        let mut out = String::new();
        let mut chars = input[start + 1..].char_indices();
        while let Some((offset, ch)) = chars.next() {
            match ch {
                '"' => return Ok((out, start + 1 + offset + 1)),
                '\\' => match chars.next() {
                    Some((_, escaped @ ('"' | '\\'))) => out.push(escaped),
                    Some((_, other)) => {
                        return Err(format!("unsupported string escape \\{other} in Dune file"));
                    }
                    None => return Err("unterminated string in Dune file".into()),
                },
                c if c.is_control() => {
                    return Err("control character in Dune string".into());
                }
                c => out.push(c),
            }
        }
        Err("unterminated string in Dune file".into())
    }

    fn parse_one(input: &str, mut pos: usize) -> Result<(Sexp, usize), String> {
        pos = skip_ws_and_comments(input, pos);
        let rest = &input[pos..];
        let Some(first) = rest.chars().next() else {
            return Err("unexpected end of Dune S-expression".into());
        };
        match first {
            '(' => {
                pos += 1;
                let mut items = Vec::new();
                loop {
                    pos = skip_ws_and_comments(input, pos);
                    if pos >= input.len() {
                        return Err("unbalanced Dune S-expression".into());
                    }
                    if input.as_bytes()[pos] == b')' {
                        return Ok((Sexp::List(items), pos + 1));
                    }
                    let (item, next) = parse_one(input, pos)?;
                    items.push(item);
                    pos = next;
                }
            }
            ')' => Err("unbalanced Dune S-expression".into()),
            '"' => {
                let (value, next) = parse_quoted(input, pos)?;
                Ok((Sexp::Atom(value), next))
            }
            _ => {
                let end = rest
                    .char_indices()
                    .find(|(_, ch)| ch.is_ascii_whitespace() || matches!(ch, ';' | '(' | ')' | '"'))
                    .map_or(input.len(), |(offset, _)| pos + offset);
                let atom = &input[pos..end];
                if atom.chars().any(char::is_control) {
                    return Err("control character in Dune atom".into());
                }
                Ok((Sexp::Atom(atom.to_owned()), end))
            }
        }
    }

    let mut items = Vec::new();
    let mut pos = skip_ws_and_comments(input, 0);
    while pos < input.len() {
        let (item, next) = parse_one(input, pos)?;
        items.push(item);
        pos = skip_ws_and_comments(input, next);
    }
    Ok(items)
}

fn check_no_expansion(value: &str, context: &str) -> Result<(), String> {
    if value.contains("%{") || value.contains('}') {
        return Err(format!("unsupported Dune expansion in {context}: {value}"));
    }
    Ok(())
}

fn validate_binary_name(name: &str) -> Result<(), String> {
    if name.is_empty()
        || name == "."
        || name == ".."
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return Err(format!("invalid binary name: {name}"));
    }
    Ok(())
}

fn relative_utf8(root: &Path, path: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(root)
        .map_err(|_| format!("path escapes source root: {}", path.display()))?;
    let text = rel
        .to_str()
        .ok_or_else(|| format!("non-UTF-8 path: {}", rel.display()))?;
    if text.chars().any(char::is_control) {
        return Err(format!("path contains control character: {text}"));
    }
    Ok(text.to_owned())
}

fn resolve_within_root(base: &Path, root: &Path, rel: &str, context: &str) -> Result<PathBuf, String> {
    if rel.is_empty() || rel.chars().any(char::is_control) {
        return Err(format!("invalid path in {context}: {rel:?}"));
    }
    check_no_expansion(rel, context)?;
    let rel_path = Path::new(rel);
    let mut current = base.to_path_buf();
    for component in rel_path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !current.pop() || !current.starts_with(root) {
                    return Err(format!("path escapes source root in {context}: {rel}"));
                }
            }
            Component::Normal(part) => {
                current.push(part);
                if fs::symlink_metadata(&current)
                    .is_ok_and(|meta| meta.file_type().is_symlink())
                {
                    let target = fs::canonicalize(&current).map_err(|error| {
                        format!("unresolved symlink in {context} ({rel}): {error}")
                    })?;
                    if !target.starts_with(root) {
                        return Err(format!("path escapes source root in {context}: {rel}"));
                    }
                    current = target;
                }
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err(format!("absolute path is not allowed in {context}: {rel}"));
            }
        }
    }
    if !current.starts_with(root) {
        return Err(format!("path escapes source root in {context}: {rel}"));
    }
    Ok(current)
}

fn resolve_existing_file(
    base: &Path,
    root: &Path,
    rel: &str,
    context: &str,
) -> Result<String, String> {
    let candidate = resolve_within_root(base, root, rel, context)?;
    let real = fs::canonicalize(&candidate)
        .map_err(|error| format!("unresolved file in {context} ({rel}): {error}"))?;
    if !real.starts_with(root) {
        return Err(format!("path escapes source root in {context}: {rel}"));
    }
    if !real.is_file() {
        return Err(format!("input is not a regular file in {context}: {rel}"));
    }
    relative_utf8(root, &real)
}

fn dune_declares_executable(dune_path: &Path, stem: &str) -> Result<bool, String> {
    let text = fs::read_to_string(dune_path)
        .map_err(|error| format!("{}: {error}", dune_path.display()))?;
    let stanzas = parse_sexps(&text)?;
    Ok(stanzas.iter().any(|stanza| {
        let Sexp::List(fields) = stanza else {
            return false;
        };
        let Some((Sexp::Atom(head), rest)) = fields.split_first() else {
            return false;
        };
        match head.as_str() {
            "executable" => rest.iter().any(|field| {
                matches!(
                    field,
                    Sexp::List(items)
                        if matches!(
                            items.as_slice(),
                            [Sexp::Atom(key), Sexp::Atom(name)] if key == "name" && name == stem
                        )
                )
            }),
            "executables" => rest.iter().any(|field| {
                let Sexp::List(items) = field else {
                    return false;
                };
                matches!(items.first(), Some(Sexp::Atom(key)) if key == "names")
                    && items[1..]
                        .iter()
                        .any(|item| matches!(item, Sexp::Atom(name) if name == stem))
            }),
            _ => false,
        }
    }))
}

fn resolve_example_binary(
    cram_dir: &Path,
    root: &Path,
    rel: &str,
) -> Result<(String, String), String> {
    let candidate = resolve_within_root(cram_dir, root, rel, "binaries")?;
    let file_name = candidate
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("invalid binary target path: {rel}"))?;
    let stem = file_name
        .strip_suffix(".exe")
        .ok_or_else(|| format!("expected .exe binary target: {rel}"))?;
    validate_binary_name(stem)?;

    let parent = candidate
        .parent()
        .ok_or_else(|| format!("binary target has no parent directory: {rel}"))?;
    let parent_real = fs::canonicalize(parent)
        .map_err(|error| format!("unresolved binary directory ({rel}): {error}"))?;
    if !parent_real.starts_with(root) || !parent_real.is_dir() {
        return Err(format!("path escapes source root in binaries: {rel}"));
    }

    let resolved_rel = if fs::symlink_metadata(&candidate).is_ok() {
        let real = fs::canonicalize(&candidate)
            .map_err(|error| format!("unresolved binary symlink ({rel}): {error}"))?;
        if !real.starts_with(root) {
            return Err(format!("path escapes source root in binaries: {rel}"));
        }
        if !real.is_file() {
            return Err(format!("binary path is not a regular file: {rel}"));
        }
        relative_utf8(root, &real)?
    } else {
        relative_utf8(root, &parent_real.join(file_name))?
    };

    let dune_file = fs::canonicalize(parent_real.join("dune"))
        .map_err(|error| format!("missing example dune for {rel}: {error}"))?;
    if !dune_file.starts_with(root) {
        return Err(format!("path escapes source root in binaries: {rel}"));
    }
    if !dune_file.is_file() {
        return Err(format!("example dune is not a regular file for {rel}"));
    }
    if !dune_declares_executable(&dune_file, stem)? {
        return Err(format!(
            "example binary target {stem} is not declared in {}",
            dune_file.display()
        ));
    }

    Ok((stem.to_owned(), resolved_rel))
}

struct CramStanza {
    bin_deps: BTreeSet<String>,
    aux_files: Vec<String>,
    setup_scripts: Vec<String>,
    shell: String,
}

fn parse_cram_stanza(fields: &[Sexp], cram_dir: &Path, root: &Path) -> Result<CramStanza, String> {
    let mut bin_deps = BTreeSet::new();
    let mut aux_seen = BTreeSet::new();
    let mut aux_files = Vec::new();
    let mut setup_seen = BTreeSet::new();
    let mut setup_scripts = Vec::new();
    let mut saw_deps = false;
    let mut saw_setup = false;
    let mut shell: Option<String> = None;

    for field in fields {
        let items = field.as_list("cram stanza")?;
        let Some((head, values)) = items.split_first() else {
            return Err("empty cram field".into());
        };
        match head.as_atom("cram field name")? {
            "deps" => {
                if saw_deps {
                    return Err("duplicate cram field: deps".into());
                }
                saw_deps = true;
                for value in values {
                    let atom = value.as_atom("cram deps")?;
                    if let Some(inner) = atom.strip_prefix("%{bin:").and_then(|s| s.strip_suffix('}'))
                    {
                        validate_binary_name(inner)?;
                        if !bin_deps.insert(inner.to_owned()) {
                            return Err(format!("duplicate binary dependency: %{{bin:{inner}}}"));
                        }
                    } else {
                        check_no_expansion(atom, "cram deps")?;
                        let path = resolve_existing_file(cram_dir, root, atom, "cram deps")?;
                        if !aux_seen.insert(path.clone()) {
                            return Err(format!("duplicate auxiliary dependency: {path}"));
                        }
                        aux_files.push(path);
                    }
                }
            }
            "setup_scripts" => {
                if saw_setup {
                    return Err("duplicate cram field: setup_scripts".into());
                }
                saw_setup = true;
                for value in values {
                    let atom = value.as_atom("cram setup_scripts")?;
                    let path =
                        resolve_existing_file(cram_dir, root, atom, "cram setup_scripts")?;
                    if !setup_seen.insert(path.clone()) {
                        return Err(format!("duplicate setup script: {path}"));
                    }
                    setup_scripts.push(path);
                }
            }
            "shell" => {
                if shell.is_some() {
                    return Err("duplicate cram field: shell".into());
                }
                let [value] = values else {
                    return Err("cram shell field must have exactly one argument".into());
                };
                let name = value.as_atom("cram shell")?;
                check_no_expansion(name, "cram shell")?;
                validate_binary_name(name)?;
                shell = Some(name.to_owned());
            }
            other => return Err(format!("unsupported cram field: {other}")),
        }
    }

    if !saw_deps {
        return Err("missing cram field: deps".into());
    }
    let shell = shell.ok_or("missing cram field: shell")?;
    Ok(CramStanza {
        bin_deps,
        aux_files,
        setup_scripts,
        shell,
    })
}

fn parse_env_stanza(
    fields: &[Sexp],
    cram_dir: &Path,
    root: &Path,
) -> Result<BTreeMap<String, BinaryProvider>, String> {
    let [profile] = fields else {
        return Err("expected exactly one env profile in test/cram/dune".into());
    };
    let profile_items = profile.as_list("env profile")?;
    let Some((head, profile_fields)) = profile_items.split_first() else {
        return Err("empty env profile".into());
    };
    if head.as_atom("env profile name")? != "_" {
        return Err("unsupported env profile; only '_' is allowed".into());
    }
    let [binaries_field] = profile_fields else {
        return Err("expected exactly one binaries field in env profile".into());
    };
    let bin_items = binaries_field.as_list("env binaries")?;
    let Some((head, entries)) = bin_items.split_first() else {
        return Err("empty env binaries field".into());
    };
    if head.as_atom("env field name")? != "binaries" {
        return Err(format!(
            "unsupported env field: {}",
            head.as_atom("env field name")?
        ));
    }

    let mut providers = BTreeMap::new();
    for entry in entries {
        let (alias, target) = match entry {
            Sexp::Atom(rel) => resolve_example_binary(cram_dir, root, rel)?,
            Sexp::List(items) => match items.as_slice() {
                [Sexp::Atom(rel), Sexp::Atom(kw), Sexp::Atom(alias)] if kw == "as" => {
                    validate_binary_name(alias)?;
                    let (_, target) = resolve_example_binary(cram_dir, root, rel)?;
                    (alias.clone(), target)
                }
                _ => return Err("unsupported binaries entry in env stanza".into()),
            },
        };
        if providers
            .insert(alias.clone(), BinaryProvider::ExampleBinary(target))
            .is_some()
        {
            return Err(format!("duplicate binary provider for {alias}"));
        }
    }
    Ok(providers)
}

fn collect_cram_tests(cram_dir: &Path, root: &Path) -> Result<Vec<String>, String> {
    let mut tests = Vec::new();
    for entry in
        fs::read_dir(cram_dir).map_err(|error| format!("{}: {error}", cram_dir.display()))?
    {
        let entry = entry.map_err(|error| error.to_string())?;
        let file_name = entry.file_name();
        if !file_name
            .to_str()
            .is_some_and(|name| name.ends_with(".t"))
        {
            continue;
        }
        let path = entry.path();
        let real = fs::canonicalize(&path)
            .map_err(|error| format!("unresolved cram test ({}): {error}", path.display()))?;
        if !real.starts_with(root) {
            return Err(format!("path escapes source root: {}", path.display()));
        }
        if !real.is_file() {
            return Err(format!(
                "cram test entry is not a regular file: {}",
                path.display()
            ));
        }
        tests.push(relative_utf8(root, &real)?);
    }
    tests.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
    if tests.is_empty() {
        return Err("no .t cram tests found in test/cram".into());
    }
    Ok(tests)
}

/// Statically discover Dream cram metadata from a pinned source root.
pub(crate) fn discover(source_root: &Path) -> Result<DreamCramMetadata, String> {
    let root = fs::canonicalize(source_root)
        .map_err(|error| format!("{}: {error}", source_root.display()))?;
    if !root.is_dir() {
        return Err(format!("source root is not a directory: {}", root.display()));
    }

    let rev_rel = resolve_existing_file(&root, &root, ".fetched-rev", ".fetched-rev")?;
    let fetched_rev = fs::read_to_string(root.join(rev_rel))
        .map_err(|error| format!("failed to read .fetched-rev: {error}"))?;
    if fetched_rev.trim() != DREAM_REVISION {
        return Err(format!(
            "Dream revision mismatch: expected {DREAM_REVISION}, got {}",
            fetched_rev.trim()
        ));
    }

    let cram_dir = fs::canonicalize(root.join("test/cram"))
        .map_err(|error| format!("missing test/cram: {error}"))?;
    if !cram_dir.starts_with(&root) || !cram_dir.is_dir() {
        return Err("test/cram escapes source root or is not a directory".into());
    }

    let definition = resolve_existing_file(&root, &root, DREAM_CRAM_DUNE, DREAM_CRAM_DUNE)?;
    let dune_text = fs::read_to_string(root.join(&definition))
        .map_err(|error| format!("{definition}: {error}"))?;
    let stanzas = parse_sexps(&dune_text)?;

    let mut cram_fields = None;
    let mut env_fields = None;
    for stanza in &stanzas {
        let items = stanza.as_list("top-level stanza")?;
        let Some((head, rest)) = items.split_first() else {
            return Err("empty top-level stanza in test/cram/dune".into());
        };
        match head.as_atom("stanza name")? {
            "cram" if cram_fields.is_none() => cram_fields = Some(rest),
            "cram" => return Err("duplicate cram stanza in test/cram/dune".into()),
            "env" if env_fields.is_none() => env_fields = Some(rest),
            "env" => return Err("duplicate env stanza in test/cram/dune".into()),
            other => return Err(format!("unsupported top-level stanza: {other}")),
        }
    }

    let cram = parse_cram_stanza(
        cram_fields.ok_or("missing cram stanza in test/cram/dune")?,
        &cram_dir,
        &root,
    )?;
    let mut binaries = parse_env_stanza(
        env_fields.ok_or("missing env stanza in test/cram/dune")?,
        &cram_dir,
        &root,
    )?;

    for name in &cram.bin_deps {
        if EXTERNAL_COMMANDS.contains(&name.as_str()) {
            if binaries.contains_key(name) {
                return Err(format!(
                    "duplicate binary provider for {name}: example binary collides with external command"
                ));
            }
            binaries.insert(name.clone(), BinaryProvider::ExternalCommand(name.clone()));
        } else if !binaries.contains_key(name) {
            return Err(format!("unresolved binary dependency: %{{bin:{name}}}"));
        }
    }

    if !binaries.contains_key(&cram.shell) {
        return Err(format!("unresolved shell dependency: {}", cram.shell));
    }

    let tests = collect_cram_tests(&cram_dir, &root)?;

    Ok(DreamCramMetadata {
        revision: DREAM_REVISION.into(),
        definition,
        tests,
        shell: cram.shell,
        setup_scripts: cram.setup_scripts,
        aux_files: cram.aux_files,
        binaries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static UNIQUE: AtomicUsize = AtomicUsize::new(0);

    const DREAM_EXAMPLES: &[(&str, &str, Option<&str>)] = &[
        ("1-hello", "hello", None),
        ("2-middleware", "middleware", None),
        ("3-router", "router", None),
        ("4-counter", "counter", None),
        ("5-promise", "promise", None),
        ("6-echo", "echo", Some("echo-server")),
        ("7-template", "template", None),
        ("8-debug", "debug", None),
        ("9-error", "error", None),
        ("a-log", "log", None),
        ("b-session", "session", None),
        ("c-cookie", "cookie", None),
        ("d-form", "form", None),
        ("e-json", "json", None),
        ("f-static", "static", None),
        ("g-upload", "upload", None),
        ("h-sql", "sql", None),
        ("i-graphql", "graphql", None),
        ("j-stream", "stream", None),
        ("k-websocket", "websocket", None),
        ("l-https", "https", None),
        ("w-query", "query", None),
        ("w-flash", "flash", None),
        ("w-content-security-policy", "content_security_policy", None),
        ("w-one-binary", "one_binary", None),
        ("w-multipart-dump", "multipart_dump", None),
        ("w-upload-stream", "upload_stream", None),
        ("w-template-files", "server", Some("template-files")),
        ("w-template-logic", "template", Some("template-logic")),
        ("w-template-stream", "template_stream", None),
        ("w-tyxml", "tyxml", None),
    ];

    const DREAM_CRAM_FILES: &[&str] = &[
        "1-hello.t",
        "2-middleware.t",
        "3-router.t",
        "4-counter.t",
        "5-promise.t",
        "6-echo.t",
        "7-template.t",
        "8-debug.t",
        "9-error.t",
        "a-log.t",
        "b-session.t",
        "c-cookie.t",
        "d-form.t",
        "e-json.t",
        "f-static.t",
        "g-upload.t",
        "h-sql.t",
        "i-graphql.t",
        "j-stream.t",
        "k-websocket.t",
        "l-https.t",
        "w-content-security-policy.t",
        "w-flash.t",
        "w-multipart-dump.t",
        "w-one-binary.t",
        "w-query.t",
        "w-template-files.t",
        "w-template-logic.t",
        "w-template-stream.t",
        "w-tyxml.t",
        "w-upload-stream.t",
    ];

    struct Scratch {
        root: PathBuf,
        outside: PathBuf,
    }

    impl Scratch {
        fn new() -> Self {
            let id = UNIQUE.fetch_add(1, Ordering::Relaxed);
            let base = std::env::temp_dir().join(format!(
                "mimoid-0461-dream-cram-{}-{id}",
                std::process::id()
            ));
            let root = base.join("source");
            let outside = base.join("outside");
            fs::create_dir_all(&root).unwrap();
            fs::create_dir_all(&outside).unwrap();
            Self { root, outside }
        }

        fn write(&self, rel: &str, contents: &str) -> PathBuf {
            let path = self.root.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, contents).unwrap();
            path
        }

        fn write_outside(&self, rel: &str, contents: &str) -> PathBuf {
            let path = self.outside.join(rel);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(&path, contents).unwrap();
            path
        }

        fn write_dream_fixture(&self) {
            self.write(".fetched-rev", &format!("{DREAM_REVISION}\n"));
            self.write("test/cram/common.sh", "#!/bin/sh\n");
            self.write("test/cram/websocket_client.js", "// client\n");
            for file in DREAM_CRAM_FILES {
                self.write(&format!("test/cram/{file}"), "  $ true\n");
            }
            let mut deps = Vec::new();
            let mut bins = Vec::new();
            for (dir, stem, alias) in DREAM_EXAMPLES {
                let name = alias.unwrap_or(stem);
                deps.push(format!("  %{{bin:{name}}}"));
                let rel = format!("../../example/{dir}/{stem}.exe");
                bins.push(match alias {
                    Some(alias) => format!("   ({rel} as {alias})"),
                    None => format!("   {rel}"),
                });
                self.write(
                    &format!("example/{dir}/dune"),
                    &format!("(executable\n (name {stem})\n (libraries dream))\n"),
                );
            }
            deps.push("  %{bin:bash}".into());
            deps.push("  %{bin:node}".into());
            deps.push("  websocket_client.js".into());
            let dune = format!(
                "(cram\n (deps\n{})\n (setup_scripts common.sh)\n (shell bash))\n\n(env\n (_\n  (binaries\n{})))\n",
                deps.join("\n"),
                bins.join("\n")
            );
            self.write(DREAM_CRAM_DUNE, &dune);
        }

        fn write_minimal(&self, dune: &str) {
            self.write(".fetched-rev", &format!("{DREAM_REVISION}\n"));
            self.write("test/cram/common.sh", "# setup\n");
            self.write("test/cram/websocket_client.js", "// aux\n");
            self.write("test/cram/1-hello.t", "  $ true\n");
            self.write(
                "example/1-hello/dune",
                "(executable\n (name hello)\n (libraries dream))\n",
            );
            self.write(
                "example/6-echo/dune",
                "(executable\n (name echo)\n (libraries dream))\n",
            );
            self.write(DREAM_CRAM_DUNE, dune);
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            if let Some(base) = self.root.parent() {
                let _ = fs::remove_dir_all(base);
            }
        }
    }

    #[test]
    fn root_adr0461_a1_discovers_the_fixed_dream_cram_metadata() {
        let scratch = Scratch::new();
        scratch.write_dream_fixture();
        // Add uppercase/lowercase edge check? Keep exact 31 Dream files here.
        let metadata = discover(&scratch.root).unwrap();
        assert_eq!(metadata.revision, DREAM_REVISION);
        assert_eq!(metadata.definition, DREAM_CRAM_DUNE);
        assert_eq!(metadata.shell, "bash");
        assert_eq!(metadata.setup_scripts, vec!["test/cram/common.sh"]);
        assert_eq!(metadata.aux_files, vec!["test/cram/websocket_client.js"]);
        assert_eq!(metadata.tests.len(), 31);
        let mut expected_tests: Vec<String> = DREAM_CRAM_FILES
            .iter()
            .map(|name| format!("test/cram/{name}"))
            .collect();
        expected_tests.sort_by(|a, b| a.as_bytes().cmp(b.as_bytes()));
        assert_eq!(metadata.tests, expected_tests);

        assert_eq!(metadata.binaries.len(), 33);
        assert_eq!(
            metadata.binaries.get("hello"),
            Some(&BinaryProvider::ExampleBinary(
                "example/1-hello/hello.exe".into()
            ))
        );
        assert_eq!(
            metadata.binaries.get("echo-server"),
            Some(&BinaryProvider::ExampleBinary(
                "example/6-echo/echo.exe".into()
            ))
        );
        assert_eq!(
            metadata.binaries.get("template-files"),
            Some(&BinaryProvider::ExampleBinary(
                "example/w-template-files/server.exe".into()
            ))
        );
        assert_eq!(
            metadata.binaries.get("template-logic"),
            Some(&BinaryProvider::ExampleBinary(
                "example/w-template-logic/template.exe".into()
            ))
        );
        assert_eq!(
            metadata.binaries.get("bash"),
            Some(&BinaryProvider::ExternalCommand("bash".into()))
        );
        assert_eq!(
            metadata.binaries.get("node"),
            Some(&BinaryProvider::ExternalCommand("node".into()))
        );

        let records = metadata.to_records();
        assert!(records.contains(&("revision", DREAM_REVISION.into())));
        assert!(records.contains(&("definition", DREAM_CRAM_DUNE.into())));
        assert!(records.contains(&("shell", "bash".into())));
        assert!(records.contains(&("setup-script", "test/cram/common.sh".into())));
        assert!(records.contains(&("aux-file", "test/cram/websocket_client.js".into())));
        assert!(records.contains(&("external-command", "bash\tbash".into())));
        assert!(records.contains(&("external-command", "node\tnode".into())));
        assert!(records.contains(&("execution", "not-run".into())));
        assert!(
            !records
                .iter()
                .any(|(k, v)| k.contains("pass") || v.contains("approved") || v == "pass")
        );
    }

    #[test]
    fn root_adr0461_i1_sorts_test_paths_in_raw_byte_order() {
        let scratch = Scratch::new();
        scratch.write_minimal(
            "(cram (deps %{bin:hello} %{bin:bash} websocket_client.js) (setup_scripts common.sh) (shell bash))\n\
             (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
        );
        scratch.write("test/cram/Z.t", "");
        scratch.write("test/cram/a.t", "");
        scratch.write("test/cram/_.t", "");
        let metadata = discover(&scratch.root).unwrap();
        assert_eq!(
            metadata.tests,
            vec![
                "test/cram/1-hello.t",
                "test/cram/Z.t",
                "test/cram/_.t",
                "test/cram/a.t",
            ]
        );
    }

    #[test]
    fn root_adr0461_i1_rejects_an_unresolved_cram_binary() {
        let cases: &[(&str, &str)] = &[
            (
                "(cram (deps %{bin:missing} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unresolved",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe (../../example/6-echo/echo.exe as hello))))\n",
                "duplicate binary provider",
            ),
            (
                "(cram (deps %{bin:echo-server} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries (../../example/1-hello/hello.exe as echo-server) (../../example/6-echo/echo.exe as echo-server))))\n",
                "duplicate binary provider",
            ),
            (
                "(cram (deps %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries (../../example/1-hello/hello.exe as bash))))\n",
                "duplicate binary provider",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../../outside/hello.exe)))\n",
                "escapes source root",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts ../../../outside/common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "escapes source root",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash} %{env:FOO}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unsupported Dune expansion",
            ),
            (
                "(cram (deps %{exe:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unsupported Dune expansion",
            ),
            (
                "(cram (deps %{bin:%{env:NAME}} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "invalid binary name",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts %{workspace_root}/common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unsupported Dune expansion",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/nonexistent.exe)))\n",
                "not declared",
            ),
            (
                "(cram (deps %{bin:hello}) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "shell",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash) (enabled_if true))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unsupported cram field",
            ),
            (
                "(cram (deps %{bin:hello} %{bin:bash} (file websocket_client.js)) (setup_scripts common.sh) (shell bash))\n\
                 (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
                "unsupported",
            ),
        ];

        for (dune, needle) in cases {
            let scratch = Scratch::new();
            scratch.write_minimal(dune);
            let error = discover(&scratch.root).expect_err(&format!("expected error for: {dune}"));
            assert!(
                error.contains(needle),
                "expected error containing {needle:?}, got {error:?} for:\n{dune}"
            );
        }
    }

    #[test]
    fn root_adr0461_i1_rejects_symlinks_escaping_source_root() {
        let valid_dune = "(cram (deps %{bin:hello} %{bin:bash} websocket_client.js) (setup_scripts common.sh) (shell bash))\n\
                          (env (_ (binaries ../../example/1-hello/hello.exe)))\n";

        // Symlinked .t file escaping root.
        let s1 = Scratch::new();
        s1.write_minimal(valid_dune);
        let outside_t = s1.write_outside("escape.t", "  $ echo nope\n");
        symlink(&outside_t, s1.root.join("test/cram/escape.t")).unwrap();
        let err = discover(&s1.root).unwrap_err();
        assert!(err.contains("escapes source root"), "{err}");

        // Symlinked setup script escaping root.
        let s2 = Scratch::new();
        s2.write_minimal(valid_dune);
        let outside_sh = s2.write_outside("common.sh", "# evil\n");
        fs::remove_file(s2.root.join("test/cram/common.sh")).unwrap();
        symlink(&outside_sh, s2.root.join("test/cram/common.sh")).unwrap();
        let err = discover(&s2.root).unwrap_err();
        assert!(err.contains("escapes source root"), "{err}");

        // Symlinked aux file escaping root.
        let s3 = Scratch::new();
        s3.write_minimal(valid_dune);
        let outside_js = s3.write_outside("websocket_client.js", "// evil\n");
        fs::remove_file(s3.root.join("test/cram/websocket_client.js")).unwrap();
        symlink(&outside_js, s3.root.join("test/cram/websocket_client.js")).unwrap();
        let err = discover(&s3.root).unwrap_err();
        assert!(err.contains("escapes source root"), "{err}");

        // Symlinked example directory escaping root.
        let s4 = Scratch::new();
        s4.write_minimal(valid_dune);
        let outside_dir = s4.outside.join("1-hello");
        fs::create_dir_all(&outside_dir).unwrap();
        fs::write(
            outside_dir.join("dune"),
            "(executable (name hello) (libraries dream))\n",
        )
        .unwrap();
        fs::remove_dir_all(s4.root.join("example/1-hello")).unwrap();
        symlink(&outside_dir, s4.root.join("example/1-hello")).unwrap();
        let err = discover(&s4.root).unwrap_err();
        assert!(err.contains("escapes source root"), "{err}");

        // Symlinked example binary escaping root.
        let s5 = Scratch::new();
        s5.write_minimal(valid_dune);
        let outside_exe = s5.write_outside("hello.exe", "fake");
        symlink(&outside_exe, s5.root.join("example/1-hello/hello.exe")).unwrap();
        let err = discover(&s5.root).unwrap_err();
        assert!(err.contains("escapes source root"), "{err}");
    }

    #[test]
    fn root_adr0461_i1_rejects_unpinned_revision_and_comments_are_ignored() {
        let s1 = Scratch::new();
        s1.write_dream_fixture();
        s1.write(
            ".fetched-rev",
            "0000000000000000000000000000000000000000\n",
        );
        let err = discover(&s1.root).unwrap_err();
        assert!(err.contains("revision mismatch"), "{err}");

        let s2 = Scratch::new();
        s2.write_minimal(
            "; comment (ignored)\n\
             (cram (deps %{bin:hello} %{bin:bash} websocket_client.js)\n\
              ; another comment\n\
              (setup_scripts common.sh)\n\
              (shell bash))\n\
             (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
        );
        let metadata = discover(&s2.root).unwrap();
        assert_eq!(metadata.binaries.len(), 2);

        // Missing .fetched-rev.
        let s3 = Scratch::new();
        s3.write_dream_fixture();
        fs::remove_file(s3.root.join(".fetched-rev")).unwrap();
        let err = discover(&s3.root).unwrap_err();
        assert!(err.contains(".fetched-rev"), "{err}");

        // Duplicate stanza rejected.
        let s4 = Scratch::new();
        s4.write_minimal(
            "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
             (cram (deps %{bin:bash}) (shell bash))\n\
             (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
        );
        let err = discover(&s4.root).unwrap_err();
        assert!(err.contains("cram"), "{err}");

        // Non-`_` env profile rejected.
        let s5 = Scratch::new();
        s5.write_minimal(
            "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts common.sh) (shell bash))\n\
             (env (dev (binaries ../../example/1-hello/hello.exe)))\n",
        );
        let err = discover(&s5.root).unwrap_err();
        assert!(err.contains("env profile"), "{err}");

        // Absolute path rejected.
        let s6 = Scratch::new();
        s6.write_minimal(
            "(cram (deps %{bin:hello} %{bin:bash}) (setup_scripts /etc/hosts) (shell bash))\n\
             (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
        );
        let err = discover(&s6.root).unwrap_err();
        assert!(err.contains("absolute path"), "{err}");
    }

    #[test]
    fn root_adr0461_i1_supports_executables_stanza_and_comments_in_example_dune() {
        let scratch = Scratch::new();
        scratch.write_minimal(
            "(cram (deps %{bin:hello} %{bin:bash} websocket_client.js) (setup_scripts common.sh) (shell bash))\n\
             (env (_ (binaries ../../example/1-hello/hello.exe)))\n",
        );
        scratch.write(
            "example/1-hello/dune",
            "(executables (names other hello) (libraries dream))\n",
        );
        let metadata = discover(&scratch.root).unwrap();
        assert_eq!(
            metadata.binaries.get("hello"),
            Some(&BinaryProvider::ExampleBinary(
                "example/1-hello/hello.exe".into()
            ))
        );
    }

    #[test]
    fn root_adr0461_i1_rejects_unbalanced_or_unterminated_sexp() {
        let s1 = Scratch::new();
        s1.write_minimal("(cram (deps %{bin:bash}) (shell bash)");
        assert!(discover(&s1.root).unwrap_err().contains("unbalanced"));

        let s2 = Scratch::new();
        s2.write_minimal("(cram (deps \"unterminated");
        assert!(discover(&s2.root).unwrap_err().contains("unterminated"));

        let s3 = Scratch::new();
        s3.write_minimal("(cram (deps \"line1\nline2\") (shell bash))\n(env (_ (binaries)))");
        assert!(discover(&s3.root).unwrap_err().contains("control character"));
    }
}
