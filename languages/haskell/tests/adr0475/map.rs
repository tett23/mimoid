//! `formal/HaskellThreads.map.tsv`: what each name of `threads.c` is in the model.

use std::collections::{BTreeMap, BTreeSet};

/// What a name is not in the model.
const OUTSIDE: &str = "-";
/// What a function is that changes nothing that the model has.
pub const UNCHANGED: &str = "UNCHANGED";

/// The model's side of a name, by its kind and the name in C.
pub type Map = BTreeMap<(String, String), String>;

pub fn read(text: &str) -> Result<Map, String> {
    let mut map = Map::new();
    for line in text.lines() {
        let columns: Vec<&str> = line.split('\t').collect();
        let [kind, name, model, why] = columns[..] else {
            return Err(format!("not four columns: `{line}`"));
        };
        if [kind, name, model, why].iter().any(|c| c.trim().is_empty()) {
            return Err(format!("an empty column: `{line}`"));
        }
        if model == OUTSIDE && !why.contains("(ADR ") {
            return Err(format!("{name} is not in the model, and no ADR says why"));
        }
        if map
            .insert((kind.to_owned(), name.to_owned()), model.to_owned())
            .is_some()
        {
            return Err(format!("{name} is there twice"));
        }
    }
    Ok(map)
}

/// The functions that the model does not have.
pub fn outside(map: &Map) -> Vec<&str> {
    (map.iter()
        .filter(|((kind, _), model)| kind == "function" && *model == OUTSIDE))
    .map(|((_, name), _)| name.as_str())
    .collect()
}

/// The names of `threads.c` that the map must have: the functions that take the lock, the places
/// and the parts of a thread, and the variables of the file.
pub fn names(threads_c: &str) -> BTreeSet<(String, String)> {
    let text = without_comments(threads_c);
    let mut found = BTreeSet::new();
    let mut add = |kind: &str, name: &str| found.insert((kind.to_owned(), name.to_owned()));
    let mut function = "";
    for line in text.lines() {
        if line.starts_with("static ") && line.ends_with('{') && line.contains('(') {
            function = last_word(line.split('(').next().unwrap_or_default());
        } else if line.starts_with("static ")
            && !line
                .split(['=', ';'])
                .next()
                .unwrap_or_default()
                .contains('(')
        {
            // Without the values: `a = f(x), b` are the variables a and b.
            let mut depth = 0;
            let plain: String = (line.split(';').next().unwrap_or_default().chars())
                .filter(|c| {
                    depth += i32::from("({[".contains(*c));
                    let keep = depth == 0;
                    depth -= i32::from(")}]".contains(*c));
                    keep
                })
                .collect();
            for part in plain.split(',') {
                add(
                    "variable",
                    last_word(part.split('=').next().unwrap_or_default()),
                );
            }
        }
        if line.contains("pthread_mutex_lock(&t_lock)") {
            add("function", function);
        }
    }
    for line in block(&text, "enum t_place {").lines() {
        for part in line.split(',').filter(|p| p.trim().starts_with("T_")) {
            add("place", part.split('=').next().unwrap_or_default().trim());
        }
    }
    for line in block(&text, "struct thread {")
        .lines()
        .filter(|l| l.contains(';'))
    {
        for part in line.split(';').next().unwrap_or_default().split(',') {
            add(
                "field",
                last_word(part.split('[').next().unwrap_or_default()),
            );
        }
    }
    found
}

/// Checks that the map has what `threads.c` has, and that the model has what the map names.
pub fn check(map: &Map, threads_c: &str, model: &str) -> Result<(), String> {
    let (named, listed) = (
        names(threads_c),
        map.keys().cloned().collect::<BTreeSet<_>>(),
    );
    let show = |names: Vec<&(String, String)>, what: &str| {
        (names.iter())
            .map(|(kind, name)| format!("the {kind} {name} {what}\n"))
            .collect::<String>()
    };
    let mut text = show(named.difference(&listed).collect(), "is not in the map");
    text += &show(listed.difference(&named).collect(), "is not in threads.c");
    for ((_, name), of) in map
        .iter()
        .filter(|(_, of)| ![OUTSIDE, UNCHANGED].contains(&of.as_str()))
    {
        for word in of.split(", ").filter(|w| !defines(model, w)) {
            text += &format!("{word}, which the map has for {name}, is not in the model\n");
        }
    }
    if text.is_empty() { Ok(()) } else { Err(text) }
}

/// Whether the specification has a definition, a constant or a variable with this name.
fn defines(model: &str, name: &str) -> bool {
    model.lines().any(|line| {
        let code = line.split("\\*").next().unwrap_or_default();
        let definition = code
            .strip_prefix(name)
            .is_some_and(|r| r.starts_with([' ', '(']) && r.contains("=="));
        definition || code.starts_with("    ") && code.trim().trim_end_matches(',') == name
    })
}

fn last_word(text: &str) -> &str {
    text.trim().rsplit([' ', '*']).next().unwrap_or_default()
}

fn block<'a>(text: &'a str, start: &str) -> &'a str {
    let from = text
        .find(start)
        .unwrap_or_else(|| panic!("threads.c has no `{start}`"))
        + start.len();
    &text[from..from + text[from..].find("};").expect("the end of a block")]
}

fn without_comments(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("/*") {
        out += before;
        rest = after.split_once("*/").map_or("", |(_, r)| r);
    }
    out + rest
}
