//! Compile-time PikeVM Thompson NFA subset for `java.util.regex.Pattern` / `Matcher`.
//!
//! Supported syntax:
//! - Literals, `.` (matches any byte except `\n`), `^`, `$`
//! - Character classes `[...]` and `[^...]` with single characters, ranges `a-z`, and escapes
//! - Shorthands `\d`, `\D`, `\w`, `\W`, `\s`, `\S` and escaped metacharacters (`\n`, `\r`, `\t`,
//!   `\\`, `\.`, `\*`, `\+`, `\?`, `\^`, `\$`, `\(`, `\)`, `\[`, `\]`, `\|`, `\{`, `\}`, `\-`)
//! - Greedy quantifiers `*`, `+`, `?`, capturing groups `(...)`, and alternation `|`
//!
//! Unsupported pattern syntax (such as `{m,n}`, lazy quantifiers, `(?...)` constructs,
//! backreferences, non-BMP characters, or dynamic non-literal patterns) is rejected with an
//! explicit compile error.
//!
//! Runtime representation:
//! - `Pattern`: closure `(input: String, from: Int) => _Tuple4(found: Bool, start: Int, end: Int, slots: Array[Int])`
//!   where `slots` has length `2 * (group_count + 1)` storing `[start_0, end_0, start_1, end_1, ...]`.
//! - `Matcher`: `_Tuple2(pattern, input)`.

use super::{LowerCtx, TAG_TUPLE2, TAG_TUPLE4, TypedExpr, case_expr};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, if_else, int, let_in, make_con, p1, p2, prim, str_lit, throw_expr,
    var, while_loop,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

const MAX_NFA_STATES: usize = 128;
const MAX_GROUPS: usize = 32;

#[derive(Clone, Copy)]
enum Shorthand {
    Digit,
    NonDigit,
    Word,
    NonWord,
    Space,
    NonSpace,
}

#[derive(Clone)]
enum ClassItem {
    Single(u16),
    Range(u16, u16),
    Shorthand(Shorthand),
}

#[derive(Clone)]
enum Matcher {
    Literal(u16),
    Dot,
    Shorthand(Shorthand),
    Class {
        negated: bool,
        items: Vec<ClassItem>,
    },
}

enum Ast {
    Empty,
    AnchorStart,
    AnchorEnd,
    Match(Matcher),
    Seq(Vec<Ast>),
    Alt(Vec<Ast>),
    Group(usize, Box<Ast>),
    Star(Box<Ast>),
    Plus(Box<Ast>),
    Opt(Box<Ast>),
}

#[derive(Clone)]
enum Inst {
    Accept,
    Char(Matcher, usize),
    AnchorStart(usize),
    AnchorEnd(usize),
    Split(usize, usize),
    Jump(usize),
    Save(usize, usize),
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    raw: &'a str,
    groups: usize,
}

impl<'a> Parser<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            chars: raw.chars().collect(),
            pos: 0,
            raw,
            groups: 0,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn next(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn parse(mut self) -> Result<(Ast, usize), String> {
        let inner = self.parse_alt()?;
        if let Some(c) = self.peek() {
            return Err(format!(
                "unsupported or invalid regex `{}`: unexpected `{c}`",
                self.raw
            ));
        }
        let groups = self.groups;
        Ok((Ast::Group(0, Box::new(inner)), groups))
    }

    fn parse_alt(&mut self) -> Result<Ast, String> {
        let mut branches = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.pos += 1;
            branches.push(self.parse_seq()?);
        }
        if branches.len() == 1 {
            Ok(branches.pop().unwrap())
        } else {
            Ok(Ast::Alt(branches))
        }
    }

    fn parse_seq(&mut self) -> Result<Ast, String> {
        let mut items = Vec::new();
        while let Some(c) = self.peek() {
            if matches!(c, '|' | ')') {
                break;
            }
            let atom = self.parse_atom()?;
            let quant = match self.peek() {
                Some('*') => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        return Err(format!(
                            "unsupported lazy quantifier `*?` in regex `{}`",
                            self.raw
                        ));
                    }
                    Ast::Star(Box::new(atom))
                }
                Some('+') => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        return Err(format!(
                            "unsupported lazy quantifier `+?` in regex `{}`",
                            self.raw
                        ));
                    }
                    Ast::Plus(Box::new(atom))
                }
                Some('?') => {
                    self.pos += 1;
                    if self.peek() == Some('?') {
                        return Err(format!(
                            "unsupported lazy quantifier `??` in regex `{}`",
                            self.raw
                        ));
                    }
                    Ast::Opt(Box::new(atom))
                }
                Some('{') => {
                    return Err(format!(
                        "unsupported quantifier `{{...}}` in regex `{}`",
                        self.raw
                    ));
                }
                _ => atom,
            };
            items.push(quant);
        }
        Ok(match items.len() {
            0 => Ast::Empty,
            1 => items.pop().unwrap(),
            _ => Ast::Seq(items),
        })
    }

    fn parse_escape(&mut self) -> Result<ClassItem, String> {
        let Some(c) = self.next() else {
            return Err(format!("invalid regex `{}`: trailing backslash", self.raw));
        };
        Ok(match c {
            'd' => ClassItem::Shorthand(Shorthand::Digit),
            'D' => ClassItem::Shorthand(Shorthand::NonDigit),
            'w' => ClassItem::Shorthand(Shorthand::Word),
            'W' => ClassItem::Shorthand(Shorthand::NonWord),
            's' => ClassItem::Shorthand(Shorthand::Space),
            'S' => ClassItem::Shorthand(Shorthand::NonSpace),
            'n' => ClassItem::Single(b'\n' as u16),
            'r' => ClassItem::Single(b'\r' as u16),
            't' => ClassItem::Single(b'\t' as u16),
            '\\' | '.' | '*' | '+' | '?' | '^' | '$' | '(' | ')' | '[' | ']' | '|' | '{' | '}'
            | '-' => ClassItem::Single(char_to_u16(c, self.raw)?),
            _ => {
                return Err(format!(
                    "unsupported escape `\\{c}` in regex `{}`",
                    self.raw
                ));
            }
        })
    }

    fn parse_class(&mut self) -> Result<Matcher, String> {
        let negated = if self.peek() == Some('^') {
            self.pos += 1;
            true
        } else {
            false
        };
        let mut items = Vec::new();
        let mut first = true;
        loop {
            let Some(c) = self.next() else {
                return Err(format!(
                    "invalid regex `{}`: unterminated character class",
                    self.raw
                ));
            };
            if c == ']' && !first {
                break;
            }
            first = false;
            let start = if c == '\\' {
                self.parse_escape()?
            } else {
                ClassItem::Single(char_to_u16(c, self.raw)?)
            };
            if let ClassItem::Single(lo) = start
                && self.peek() == Some('-')
                && self.chars.get(self.pos + 1).copied() != Some(']')
            {
                self.pos += 1;
                let Some(end_c) = self.next() else {
                    return Err(format!(
                        "invalid regex `{}`: unterminated character class range",
                        self.raw
                    ));
                };
                let end = if end_c == '\\' {
                    match self.parse_escape()? {
                        ClassItem::Single(hi) => hi,
                        ClassItem::Shorthand(_) | ClassItem::Range(..) => {
                            return Err(format!(
                                "invalid character class range in regex `{}`",
                                self.raw
                            ));
                        }
                    }
                } else {
                    char_to_u16(end_c, self.raw)?
                };
                if lo > end {
                    return Err(format!(
                        "invalid reversed character class range in regex `{}`",
                        self.raw
                    ));
                }
                items.push(ClassItem::Range(lo, end));
            } else {
                items.push(start);
            }
        }
        Ok(Matcher::Class { negated, items })
    }

    fn parse_atom(&mut self) -> Result<Ast, String> {
        let Some(c) = self.next() else {
            return Err(format!("invalid regex `{}`: unexpected end", self.raw));
        };
        match c {
            '^' => Ok(Ast::AnchorStart),
            '$' => Ok(Ast::AnchorEnd),
            '.' => Ok(Ast::Match(Matcher::Dot)),
            '[' => Ok(Ast::Match(self.parse_class()?)),
            '(' => {
                if self.peek() == Some('?') {
                    return Err(format!(
                        "unsupported group construct `(?...)` in regex `{}`",
                        self.raw
                    ));
                }
                self.groups += 1;
                if self.groups > MAX_GROUPS {
                    return Err(format!(
                        "regex `{}` exceeds capture group limit ({MAX_GROUPS})",
                        self.raw
                    ));
                }
                let id = self.groups;
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(format!("invalid regex `{}`: unterminated group", self.raw));
                }
                Ok(Ast::Group(id, Box::new(inner)))
            }
            '\\' => Ok(Ast::Match(match self.parse_escape()? {
                ClassItem::Single(code) => Matcher::Literal(code),
                ClassItem::Shorthand(s) => Matcher::Shorthand(s),
                ClassItem::Range(..) => unreachable!(),
            })),
            '*' | '+' | '?' | '{' | '}' => {
                Err(format!("invalid regex `{}`: unexpected `{c}`", self.raw))
            }
            other => Ok(Ast::Match(Matcher::Literal(char_to_u16(other, self.raw)?))),
        }
    }
}

fn char_to_u16(c: char, raw: &str) -> Result<u16, String> {
    u16::try_from(u32::from(c))
        .map_err(|_| format!("unsupported non-BMP character `{c}` in regex `{raw}`"))
}

struct Compiler {
    insts: Vec<Inst>,
}

impl Compiler {
    fn compile(ast: &Ast) -> Result<(Vec<Inst>, usize), String> {
        let mut c = Self { insts: Vec::new() };
        let accept = c.push(Inst::Accept);
        let start = c.emit(ast, accept)?;
        Ok((c.insts, start))
    }

    fn push(&mut self, inst: Inst) -> usize {
        let id = self.insts.len();
        self.insts.push(inst);
        id
    }

    fn emit(&mut self, ast: &Ast, next: usize) -> Result<usize, String> {
        if self.insts.len() >= MAX_NFA_STATES {
            return Err("regex pattern is too complex (exceeds NFA state limit)".to_owned());
        }
        Ok(match ast {
            Ast::Empty => next,
            Ast::AnchorStart => self.push(Inst::AnchorStart(next)),
            Ast::AnchorEnd => self.push(Inst::AnchorEnd(next)),
            Ast::Match(m) => self.push(Inst::Char(m.clone(), next)),
            Ast::Seq(items) => {
                let mut target = next;
                for item in items.iter().rev() {
                    target = self.emit(item, target)?;
                }
                target
            }
            Ast::Alt(branches) => {
                let mut target = self.emit(branches.last().unwrap(), next)?;
                for branch in branches[..branches.len() - 1].iter().rev() {
                    let b = self.emit(branch, next)?;
                    target = self.push(Inst::Split(b, target));
                }
                target
            }
            Ast::Group(id, inner) => {
                let close = self.push(Inst::Save(id * 2 + 1, next));
                let body = self.emit(inner, close)?;
                self.push(Inst::Save(id * 2, body))
            }
            Ast::Opt(inner) => {
                let b = self.emit(inner, next)?;
                self.push(Inst::Split(b, next))
            }
            Ast::Star(inner) => {
                let split = self.push(Inst::Jump(0));
                let body = self.emit(inner, split)?;
                self.insts[split] = Inst::Split(body, next);
                split
            }
            Ast::Plus(inner) => {
                let split = self.push(Inst::Jump(0));
                let body = self.emit(inner, split)?;
                self.insts[split] = Inst::Split(body, next);
                body
            }
        })
    }
}

fn and_e(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, b, bool_lit(false))
}

fn or_e(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, bool_lit(true), b)
}

fn not_e(a: FrontendExpr) -> FrontendExpr {
    if_else(a, bool_lit(false), bool_lit(true))
}

fn range_e(cv: &str, lo: u16, hi: u16) -> FrontendExpr {
    and_e(
        p2(P::Ge, var(cv), int(i64::from(lo))),
        p2(P::Le, var(cv), int(i64::from(hi))),
    )
}

fn shorthand_cond(cv: &str, s: Shorthand) -> FrontendExpr {
    let is_digit = || range_e(cv, b'0' as u16, b'9' as u16);
    let is_word = || {
        or_e(
            range_e(cv, b'a' as u16, b'z' as u16),
            or_e(
                range_e(cv, b'A' as u16, b'Z' as u16),
                or_e(is_digit(), p2(P::Eq, var(cv), int(b'_' as i64))),
            ),
        )
    };
    let is_space = || or_e(p2(P::Eq, var(cv), int(32)), range_e(cv, 9, 13));
    match s {
        Shorthand::Digit => is_digit(),
        Shorthand::NonDigit => not_e(is_digit()),
        Shorthand::Word => is_word(),
        Shorthand::NonWord => not_e(is_word()),
        Shorthand::Space => is_space(),
        Shorthand::NonSpace => not_e(is_space()),
    }
}

fn matcher_cond(cv: &str, m: &Matcher) -> FrontendExpr {
    match m {
        Matcher::Literal(ch) => p2(P::Eq, var(cv), int(i64::from(*ch))),
        Matcher::Dot => p2(P::Ne, var(cv), int(b'\n' as i64)),
        Matcher::Shorthand(s) => shorthand_cond(cv, *s),
        Matcher::Class { negated, items } => {
            let mut acc = bool_lit(false);
            for item in items {
                let cond = match item {
                    ClassItem::Single(ch) => p2(P::Eq, var(cv), int(i64::from(*ch))),
                    ClassItem::Range(lo, hi) => range_e(cv, *lo, *hi),
                    ClassItem::Shorthand(s) => shorthand_cond(cv, *s),
                };
                acc = or_e(acc, cond);
            }
            if *negated { not_e(acc) } else { acc }
        }
    }
}

fn emit_seq(stmts: Vec<FrontendExpr>, tail: FrontendExpr) -> FrontendExpr {
    stmts
        .into_iter()
        .rev()
        .fold(tail, |acc, s| let_in("_", s, acc))
}

fn arr_get(arr: FrontendExpr, idx: FrontendExpr) -> FrontendExpr {
    p2(P::ArrayGet, arr, idx)
}

fn arr_set(arr: FrontendExpr, idx: FrontendExpr, val: FrontendExpr) -> FrontendExpr {
    prim(P::ArraySet, vec![arr, idx, val])
}

fn ref_get(r: &str) -> FrontendExpr {
    p1(P::RefGet, var(r))
}

fn ref_set(r: &str, val: FrontendExpr) -> FrontendExpr {
    p2(P::RefSet, var(r), val)
}

fn error_at(node: &CstNode, msg: &str) -> String {
    format!("{}:{}: {msg}", node.span.start.line, node.span.start.column)
}

fn copy_slots_expr(
    dst_expr: FrontendExpr,
    dst_off: FrontendExpr,
    src_expr: FrontendExpr,
    src_off: FrontendExpr,
    n_slots: usize,
) -> FrontendExpr {
    let mut stmts = Vec::with_capacity(n_slots);
    for k in 0..n_slots {
        let di = if k == 0 {
            dst_off.clone()
        } else {
            p2(P::Add, dst_off.clone(), int(k as i64))
        };
        let si = if k == 0 {
            src_off.clone()
        } else {
            p2(P::Add, src_off.clone(), int(k as i64))
        };
        stmts.push(arr_set(dst_expr.clone(), di, arr_get(src_expr.clone(), si)));
    }
    emit_seq(stmts, bool_lit(false))
}

fn clear_bools_expr(arr_name: &str, n_states: usize) -> FrontendExpr {
    let stmts = (0..n_states)
        .map(|q| arr_set(var(arr_name), int(q as i64), bool_lit(false)))
        .collect();
    emit_seq(stmts, bool_lit(false))
}

fn emit_pattern_finder(
    ctx: &mut LowerCtx,
    name: &str,
    insts: &[Inst],
    entry: usize,
    n_groups: usize,
) {
    let n_states = insts.len();
    let n_slots = (n_groups + 1) * 2;
    let add_fn = format!("{name}__add");
    let step_fn = format!("{name}__step");

    // `add_fn(s, len, pos, list, list_len, added, slots_arr, pc, tslots)`
    // Recursively adds epsilon-reachable threads in priority order (first wins).
    let mut dispatch = bool_lit(false);
    for (q, inst) in insts.iter().enumerate().rev() {
        let arm = match inst {
            Inst::Accept | Inst::Char(..) => {
                let copy = copy_slots_expr(
                    var("slots_arr"),
                    p2(P::Mul, int(q as i64), int(n_slots as i64)),
                    var("tslots"),
                    int(0),
                    n_slots,
                );
                let_in(
                    "idx",
                    ref_get("list_len"),
                    emit_seq(
                        vec![
                            copy,
                            arr_set(var("list"), var("idx"), int(q as i64)),
                            ref_set("list_len", p2(P::Add, var("idx"), int(1))),
                        ],
                        bool_lit(false),
                    ),
                )
            }
            Inst::Jump(next) => app(
                &add_fn,
                vec![
                    var("s"),
                    var("len"),
                    var("pos"),
                    var("list"),
                    var("list_len"),
                    var("added"),
                    var("slots_arr"),
                    int(*next as i64),
                    var("tslots"),
                ],
            ),
            Inst::Split(a, b) => emit_seq(
                vec![app(
                    &add_fn,
                    vec![
                        var("s"),
                        var("len"),
                        var("pos"),
                        var("list"),
                        var("list_len"),
                        var("added"),
                        var("slots_arr"),
                        int(*a as i64),
                        var("tslots"),
                    ],
                )],
                app(
                    &add_fn,
                    vec![
                        var("s"),
                        var("len"),
                        var("pos"),
                        var("list"),
                        var("list_len"),
                        var("added"),
                        var("slots_arr"),
                        int(*b as i64),
                        var("tslots"),
                    ],
                ),
            ),
            Inst::AnchorStart(next) => if_else(
                p2(P::Eq, var("pos"), int(0)),
                app(
                    &add_fn,
                    vec![
                        var("s"),
                        var("len"),
                        var("pos"),
                        var("list"),
                        var("list_len"),
                        var("added"),
                        var("slots_arr"),
                        int(*next as i64),
                        var("tslots"),
                    ],
                ),
                bool_lit(false),
            ),
            Inst::AnchorEnd(next) => if_else(
                p2(P::Eq, var("pos"), var("len")),
                app(
                    &add_fn,
                    vec![
                        var("s"),
                        var("len"),
                        var("pos"),
                        var("list"),
                        var("list_len"),
                        var("added"),
                        var("slots_arr"),
                        int(*next as i64),
                        var("tslots"),
                    ],
                ),
                bool_lit(false),
            ),
            Inst::Save(slot, next) => let_in(
                "old",
                arr_get(var("tslots"), int(*slot as i64)),
                emit_seq(
                    vec![
                        arr_set(var("tslots"), int(*slot as i64), var("pos")),
                        app(
                            &add_fn,
                            vec![
                                var("s"),
                                var("len"),
                                var("pos"),
                                var("list"),
                                var("list_len"),
                                var("added"),
                                var("slots_arr"),
                                int(*next as i64),
                                var("tslots"),
                            ],
                        ),
                        arr_set(var("tslots"), int(*slot as i64), var("old")),
                    ],
                    bool_lit(false),
                ),
            ),
        };
        dispatch = if_else(p2(P::Eq, var("pc"), int(q as i64)), arm, dispatch);
    }
    let add_body = if_else(
        arr_get(var("added"), var("pc")),
        bool_lit(false),
        emit_seq(
            vec![arr_set(var("added"), var("pc"), bool_lit(true))],
            dispatch,
        ),
    );
    ctx.push_runtime_fn(
        &add_fn,
        &[
            "s",
            "len",
            "pos",
            "list",
            "list_len",
            "added",
            "slots_arr",
            "pc",
            "tslots",
        ],
        add_body,
    );

    // `step_fn(s, len, pos, pc, src_slots, nlist, nlen, nadded, nslots, tslots)`
    // Advances a single `Char` instruction if it matches `s[pos]`.
    let mut step_dispatch = bool_lit(false);
    for (q, inst) in insts.iter().enumerate().rev() {
        if let Inst::Char(m, next) = inst {
            let cond = matcher_cond("ch", m);
            let arm = if_else(
                cond,
                emit_seq(
                    vec![
                        copy_slots_expr(
                            var("tslots"),
                            int(0),
                            var("src_slots"),
                            p2(P::Mul, int(q as i64), int(n_slots as i64)),
                            n_slots,
                        ),
                        app(
                            &add_fn,
                            vec![
                                var("s"),
                                var("len"),
                                p2(P::Add, var("pos"), int(1)),
                                var("nlist"),
                                var("nlen"),
                                var("nadded"),
                                var("nslots"),
                                int(*next as i64),
                                var("tslots"),
                            ],
                        ),
                    ],
                    bool_lit(false),
                ),
                bool_lit(false),
            );
            step_dispatch = if_else(p2(P::Eq, var("pc"), int(q as i64)), arm, step_dispatch);
        }
    }
    let step_body = let_in("ch", p2(P::StrByteAt, var("s"), var("pos")), step_dispatch);
    ctx.push_runtime_fn(
        &step_fn,
        &[
            "s",
            "len",
            "pos",
            "pc",
            "src_slots",
            "nlist",
            "nlen",
            "nadded",
            "nslots",
            "tslots",
        ],
        step_body,
    );

    let accept_pc = insts
        .iter()
        .position(|i| matches!(i, Inst::Accept))
        .unwrap_or(0);
    let anchored_start = matches!(insts.get(entry), Some(Inst::AnchorStart(_)));

    // Try matching starting at `st` using PikeVM.
    let try_at = let_in(
        "clist",
        p2(P::ArrayNew, int(n_states as i64), int(0)),
        let_in(
            "clen",
            p1(P::RefNew, int(0)),
            let_in(
                "cadded",
                p2(P::ArrayNew, int(n_states as i64), bool_lit(false)),
                let_in(
                    "cslots",
                    p2(P::ArrayNew, int((n_states * n_slots) as i64), int(-1)),
                    let_in(
                        "nlist",
                        p2(P::ArrayNew, int(n_states as i64), int(0)),
                        let_in(
                            "nlen",
                            p1(P::RefNew, int(0)),
                            let_in(
                                "nadded",
                                p2(P::ArrayNew, int(n_states as i64), bool_lit(false)),
                                let_in(
                                    "nslots",
                                    p2(P::ArrayNew, int((n_states * n_slots) as i64), int(-1)),
                                    let_in(
                                        "tslots",
                                        p2(P::ArrayNew, int(n_slots as i64), int(-1)),
                                        let_in(
                                            "pos",
                                            p1(P::RefNew, var("st")),
                                            let_in(
                                                "matched_here",
                                                p1(P::RefNew, bool_lit(false)),
                                                emit_seq(
                                                    vec![
                                                        app(
                                                            &add_fn,
                                                            vec![
                                                                var("s"),
                                                                var("len"),
                                                                var("st"),
                                                                var("clist"),
                                                                var("clen"),
                                                                var("cadded"),
                                                                var("cslots"),
                                                                int(entry as i64),
                                                                var("tslots"),
                                                            ],
                                                        ),
                                                        while_loop(
                                                            and_e(
                                                                p2(P::Gt, ref_get("clen"), int(0)),
                                                                p2(P::Le, ref_get("pos"), var("len")),
                                                            ),
                                                            let_in(
                                                                "p",
                                                                ref_get("pos"),
                                                                let_in(
                                                                    "k",
                                                                    p1(P::RefNew, int(0)),
                                                                    let_in(
                                                                        "stop_k",
                                                                        p1(P::RefNew, bool_lit(false)),
                                                                        emit_seq(
                                                                            vec![
                                                                                ref_set("nlen", int(0)),
                                                                                clear_bools_expr("nadded", n_states),
                                                                                while_loop(
                                                                                    and_e(
                                                                                        not_e(ref_get("stop_k")),
                                                                                        p2(
                                                                                            P::Lt,
                                                                                            ref_get("k"),
                                                                                            ref_get("clen"),
                                                                                        ),
                                                                                    ),
                                                                                    let_in(
                                                                                        "ki",
                                                                                        ref_get("k"),
                                                                                        let_in(
                                                                                            "pc",
                                                                                            arr_get(var("clist"), var("ki")),
                                                                                            emit_seq(
                                                                                                vec![ref_set(
                                                                                                    "k",
                                                                                                    p2(P::Add, var("ki"), int(1)),
                                                                                                )],
                                                                                                if_else(
                                                                                                    p2(
                                                                                                        P::Eq,
                                                                                                        var("pc"),
                                                                                                        int(accept_pc as i64),
                                                                                                    ),
                                                                                                    emit_seq(
                                                                                                        vec![
                                                                                                            copy_slots_expr(
                                                                                                                var("best"),
                                                                                                                int(0),
                                                                                                                var("cslots"),
                                                                                                                p2(
                                                                                                                    P::Mul,
                                                                                                                    int(accept_pc as i64),
                                                                                                                    int(n_slots as i64),
                                                                                                                ),
                                                                                                                n_slots,
                                                                                                            ),
                                                                                                            ref_set(
                                                                                                                "matched_here",
                                                                                                                bool_lit(true),
                                                                                                            ),
                                                                                                        ],
                                                                                                        ref_set(
                                                                                                            "stop_k",
                                                                                                            bool_lit(true),
                                                                                                        ),
                                                                                                    ),
                                                                                                    if_else(
                                                                                                        p2(P::Lt, var("p"), var("len")),
                                                                                                        app(
                                                                                                            &step_fn,
                                                                                                            vec![
                                                                                                                var("s"),
                                                                                                                var("len"),
                                                                                                                var("p"),
                                                                                                                var("pc"),
                                                                                                                var("cslots"),
                                                                                                                var("nlist"),
                                                                                                                var("nlen"),
                                                                                                                var("nadded"),
                                                                                                                var("nslots"),
                                                                                                                var("tslots"),
                                                                                                            ],
                                                                                                        ),
                                                                                                        bool_lit(false),
                                                                                                    ),
                                                                                                ),
                                                                                            ),
                                                                                        ),
                                                                                    ),
                                                                                ),
                                                                                // Copy nlist -> clist and advance pos.
                                                                                let_in(
                                                                                    "nl",
                                                                                    ref_get("nlen"),
                                                                                    let_in(
                                                                                        "ci",
                                                                                        p1(P::RefNew, int(0)),
                                                                                        emit_seq(
                                                                                            vec![
                                                                                                ref_set("clen", var("nl")),
                                                                                                while_loop(
                                                                                                    p2(P::Lt, ref_get("ci"), var("nl")),
                                                                                                    let_in(
                                                                                                        "j",
                                                                                                        ref_get("ci"),
                                                                                                        let_in(
                                                                                                            "q",
                                                                                                            arr_get(var("nlist"), var("j")),
                                                                                                            emit_seq(
                                                                                                                vec![
                                                                                                                    arr_set(
                                                                                                                        var("clist"),
                                                                                                                        var("j"),
                                                                                                                        var("q"),
                                                                                                                    ),
                                                                                                                    copy_slots_expr(
                                                                                                                        var("cslots"),
                                                                                                                        p2(P::Mul, var("q"), int(n_slots as i64)),
                                                                                                                        var("nslots"),
                                                                                                                        p2(P::Mul, var("q"), int(n_slots as i64)),
                                                                                                                        n_slots,
                                                                                                                    ),
                                                                                                                ],
                                                                                                                ref_set(
                                                                                                                    "ci",
                                                                                                                    p2(P::Add, var("j"), int(1)),
                                                                                                                ),
                                                                                                            ),
                                                                                                        ),
                                                                                                    ),
                                                                                                ),
                                                                                            ],
                                                                                            ref_set("pos", p2(P::Add, var("p"), int(1))),
                                                                                        ),
                                                                                    ),
                                                                                ),
                                                                            ],
                                                                            bool_lit(false),
                                                                        ),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                    ],
                                                    ref_get("matched_here"),
                                                ),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    );

    let max_start = if anchored_start {
        if_else(p2(P::Eq, var("from"), int(0)), int(0), int(-1))
    } else {
        var("len")
    };
    let body = let_in(
        "len",
        p1(P::StrLen, var("s")),
        let_in(
            "limit",
            max_start,
            let_in(
                "st_ref",
                p1(P::RefNew, var("from")),
                let_in(
                    "found",
                    p1(P::RefNew, bool_lit(false)),
                    let_in(
                        "best",
                        p2(P::ArrayNew, int(n_slots as i64), int(-1)),
                        emit_seq(
                            vec![while_loop(
                                and_e(
                                    not_e(ref_get("found")),
                                    p2(P::Le, ref_get("st_ref"), var("limit")),
                                ),
                                let_in(
                                    "st",
                                    ref_get("st_ref"),
                                    if_else(
                                        try_at,
                                        ref_set("found", bool_lit(true)),
                                        ref_set("st_ref", p2(P::Add, var("st"), int(1))),
                                    ),
                                ),
                            )],
                            if_else(
                                ref_get("found"),
                                make_con(
                                    TAG_TUPLE4,
                                    "_Tuple4",
                                    vec![
                                        bool_lit(true),
                                        arr_get(var("best"), int(0)),
                                        arr_get(var("best"), int(1)),
                                        var("best"),
                                    ],
                                ),
                                make_con(
                                    TAG_TUPLE4,
                                    "_Tuple4",
                                    vec![bool_lit(false), int(-1), int(-1), var("best")],
                                ),
                            ),
                        ),
                    ),
                ),
            ),
        ),
    );
    ctx.push_runtime_fn(name, &["s", "from"], body);
}

fn throw_lib_exception(ctx: &LowerCtx, short: &str, msg: &str) -> FrontendExpr {
    let class = ["scala".to_owned(), short.to_owned()];
    let exc = match ctx.resolve_class_by_parts(&class) {
        Some(csym) => app(format!("{csym}__new"), vec![str_lit(msg)]),
        None => str_lit(msg),
    };
    throw_expr(exc)
}

fn emit_replace_all_helper(ctx: &mut LowerCtx, name: &str) {
    let bad_escape = throw_lib_exception(
        ctx,
        "IllegalArgumentException",
        "character to be escaped is missing",
    );
    let bad_group_ref =
        throw_lib_exception(ctx, "IllegalArgumentException", "Illegal group reference");
    let no_group = throw_lib_exception(ctx, "IndexOutOfBoundsException", "No group");
    // Expand replacement template against `input` and `slots`.
    let expand_name = format!("{name}__expand");
    let expand_body = let_in(
        "rlen",
        p1(P::StrLen, var("repl")),
        let_in(
            "slen",
            p1(P::ArrayLen, var("slots")),
            let_in(
                "i",
                p1(P::RefNew, int(0)),
                let_in(
                    "out",
                    p1(P::RefNew, str_lit("")),
                    emit_seq(
                        vec![while_loop(
                            p2(P::Lt, ref_get("i"), var("rlen")),
                            let_in(
                                "idx",
                                ref_get("i"),
                                let_in(
                                    "ch",
                                    p2(P::StrByteAt, var("repl"), var("idx")),
                                    if_else(
                                        p2(P::Eq, var("ch"), int(b'\\' as i64)),
                                        if_else(
                                            p2(P::Lt, p2(P::Add, var("idx"), int(1)), var("rlen")),
                                            emit_seq(
                                                vec![ref_set(
                                                    "out",
                                                    p2(
                                                        P::Append,
                                                        ref_get("out"),
                                                        prim(
                                                            P::StrSlice,
                                                            vec![
                                                                var("repl"),
                                                                p2(P::Add, var("idx"), int(1)),
                                                                int(1),
                                                            ],
                                                        ),
                                                    ),
                                                )],
                                                ref_set("i", p2(P::Add, var("idx"), int(2))),
                                            ),
                                            bad_escape,
                                        ),
                                        if_else(
                                            p2(P::Eq, var("ch"), int(b'$' as i64)),
                                            if_else(
                                                and_e(
                                                    p2(
                                                        P::Lt,
                                                        p2(P::Add, var("idx"), int(1)),
                                                        var("rlen"),
                                                    ),
                                                    and_e(
                                                        p2(
                                                            P::Ge,
                                                            p2(
                                                                P::StrByteAt,
                                                                var("repl"),
                                                                p2(P::Add, var("idx"), int(1)),
                                                            ),
                                                            int(b'0' as i64),
                                                        ),
                                                        p2(
                                                            P::Le,
                                                            p2(
                                                                P::StrByteAt,
                                                                var("repl"),
                                                                p2(P::Add, var("idx"), int(1)),
                                                            ),
                                                            int(b'9' as i64),
                                                        ),
                                                    ),
                                                ),
                                                let_in(
                                                    "g",
                                                    p1(
                                                        P::RefNew,
                                                        p2(
                                                            P::Sub,
                                                            p2(
                                                                P::StrByteAt,
                                                                var("repl"),
                                                                p2(P::Add, var("idx"), int(1)),
                                                            ),
                                                            int(b'0' as i64),
                                                        ),
                                                    ),
                                                    let_in(
                                                        "j",
                                                        p1(
                                                            P::RefNew,
                                                            p2(P::Add, var("idx"), int(2)),
                                                        ),
                                                        emit_seq(
                                                            vec![while_loop(
                                                                and_e(
                                                                    p2(
                                                                        P::Lt,
                                                                        ref_get("j"),
                                                                        var("rlen"),
                                                                    ),
                                                                    let_in(
                                                                        "d",
                                                                        p2(
                                                                            P::Sub,
                                                                            p2(
                                                                                P::StrByteAt,
                                                                                var("repl"),
                                                                                ref_get("j"),
                                                                            ),
                                                                            int(b'0' as i64),
                                                                        ),
                                                                        and_e(
                                                                            and_e(
                                                                                p2(
                                                                                    P::Ge,
                                                                                    var("d"),
                                                                                    int(0),
                                                                                ),
                                                                                p2(
                                                                                    P::Le,
                                                                                    var("d"),
                                                                                    int(9),
                                                                                ),
                                                                            ),
                                                                            p2(
                                                                                P::Lt,
                                                                                p2(
                                                                                    P::Mul,
                                                                                    p2(
                                                                                        P::Add,
                                                                                        p2(
                                                                                            P::Mul,
                                                                                            ref_get("g"),
                                                                                            int(10),
                                                                                        ),
                                                                                        var("d"),
                                                                                    ),
                                                                                    int(2),
                                                                                ),
                                                                                var("slen"),
                                                                            ),
                                                                        ),
                                                                    ),
                                                                ),
                                                                let_in(
                                                                    "d2",
                                                                    p2(
                                                                        P::Sub,
                                                                        p2(
                                                                            P::StrByteAt,
                                                                            var("repl"),
                                                                            ref_get("j"),
                                                                        ),
                                                                        int(b'0' as i64),
                                                                    ),
                                                                    emit_seq(
                                                                        vec![ref_set(
                                                                            "g",
                                                                            p2(
                                                                                P::Add,
                                                                                p2(
                                                                                    P::Mul,
                                                                                    ref_get("g"),
                                                                                    int(10),
                                                                                ),
                                                                                var("d2"),
                                                                            ),
                                                                        )],
                                                                        ref_set(
                                                                            "j",
                                                                            p2(
                                                                                P::Add,
                                                                                ref_get("j"),
                                                                                int(1),
                                                                            ),
                                                                        ),
                                                                    ),
                                                                ),
                                                            )],
                                                            let_in(
                                                                "gn",
                                                                ref_get("g"),
                                                                if_else(
                                                                    p2(
                                                                        P::Ge,
                                                                        p2(
                                                                            P::Mul,
                                                                            var("gn"),
                                                                            int(2),
                                                                        ),
                                                                        var("slen"),
                                                                    ),
                                                                    no_group,
                                                                    let_in(
                                                                        "gs",
                                                                        arr_get(
                                                                            var("slots"),
                                                                            p2(
                                                                                P::Mul,
                                                                                var("gn"),
                                                                                int(2),
                                                                            ),
                                                                        ),
                                                                        let_in(
                                                                            "ge",
                                                                            arr_get(
                                                                                var("slots"),
                                                                                p2(
                                                                                    P::Add,
                                                                                    p2(
                                                                                        P::Mul,
                                                                                        var("gn"),
                                                                                        int(2),
                                                                                    ),
                                                                                    int(1),
                                                                                ),
                                                                            ),
                                                                            emit_seq(
                                                                                vec![if_else(
                                                                                    p2(
                                                                                        P::Ge,
                                                                                        var("gs"),
                                                                                        int(0),
                                                                                    ),
                                                                                    ref_set(
                                                                                        "out",
                                                                                        p2(
                                                                                            P::Append,
                                                                                            ref_get("out"),
                                                                                            prim(
                                                                                                P::StrSlice,
                                                                                                vec![
                                                                                                    var("input"),
                                                                                                    var("gs"),
                                                                                                    p2(
                                                                                                        P::Sub,
                                                                                                        var("ge"),
                                                                                                        var("gs"),
                                                                                                    ),
                                                                                                ],
                                                                                            ),
                                                                                        ),
                                                                                    ),
                                                                                    bool_lit(false),
                                                                                )],
                                                                                ref_set(
                                                                                    "i",
                                                                                    ref_get("j"),
                                                                                ),
                                                                            ),
                                                                        ),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                                bad_group_ref,
                                            ),
                                            emit_seq(
                                                vec![ref_set(
                                                    "out",
                                                    p2(
                                                        P::Append,
                                                        ref_get("out"),
                                                        prim(
                                                            P::StrSlice,
                                                            vec![var("repl"), var("idx"), int(1)],
                                                        ),
                                                    ),
                                                )],
                                                ref_set("i", p2(P::Add, var("idx"), int(1))),
                                            ),
                                        ),
                                    ),
                                ),
                            ),
                        )],
                        ref_get("out"),
                    ),
                ),
            ),
        ),
    );
    ctx.push_runtime_fn(&expand_name, &["input", "repl", "slots"], expand_body);

    let body = let_in(
        "slen",
        p1(P::StrLen, var("input")),
        let_in(
            "pos",
            p1(P::RefNew, int(0)),
            let_in(
                "res",
                p1(P::RefNew, str_lit("")),
                let_in(
                    "done",
                    p1(P::RefNew, bool_lit(false)),
                    emit_seq(
                        vec![while_loop(
                            not_e(ref_get("done")),
                            let_in(
                                "p",
                                ref_get("pos"),
                                case_expr(
                                    call_closure(var("finder"), vec![var("input"), var("p")]),
                                    vec![FrontendAlt {
                                        tag: TAG_TUPLE4,
                                        ctor_name: "_Tuple4".to_owned(),
                                        bindings: vec![
                                            "ok".to_owned(),
                                            "ms".to_owned(),
                                            "me".to_owned(),
                                            "slots".to_owned(),
                                        ],
                                        body: if_else(
                                            var("ok"),
                                            emit_seq(
                                                vec![ref_set(
                                                    "res",
                                                    p2(
                                                        P::Append,
                                                        p2(
                                                            P::Append,
                                                            ref_get("res"),
                                                            prim(
                                                                P::StrSlice,
                                                                vec![
                                                                    var("input"),
                                                                    var("p"),
                                                                    p2(P::Sub, var("ms"), var("p")),
                                                                ],
                                                            ),
                                                        ),
                                                        app(
                                                            &expand_name,
                                                            vec![
                                                                var("input"),
                                                                var("repl"),
                                                                var("slots"),
                                                            ],
                                                        ),
                                                    ),
                                                )],
                                                if_else(
                                                    p2(P::Eq, var("me"), var("ms")),
                                                    if_else(
                                                        p2(P::Ge, var("ms"), var("slen")),
                                                        ref_set("done", bool_lit(true)),
                                                        emit_seq(
                                                            vec![ref_set(
                                                                "res",
                                                                p2(
                                                                    P::Append,
                                                                    ref_get("res"),
                                                                    prim(
                                                                        P::StrSlice,
                                                                        vec![
                                                                            var("input"),
                                                                            var("ms"),
                                                                            int(1),
                                                                        ],
                                                                    ),
                                                                ),
                                                            )],
                                                            ref_set(
                                                                "pos",
                                                                p2(P::Add, var("ms"), int(1)),
                                                            ),
                                                        ),
                                                    ),
                                                    ref_set("pos", var("me")),
                                                ),
                                            ),
                                            emit_seq(
                                                vec![ref_set(
                                                    "res",
                                                    p2(
                                                        P::Append,
                                                        ref_get("res"),
                                                        prim(
                                                            P::StrSlice,
                                                            vec![
                                                                var("input"),
                                                                var("p"),
                                                                p2(P::Sub, var("slen"), var("p")),
                                                            ],
                                                        ),
                                                    ),
                                                )],
                                                ref_set("done", bool_lit(true)),
                                            ),
                                        ),
                                    }],
                                    None,
                                ),
                            ),
                        )],
                        ref_get("res"),
                    ),
                ),
            ),
        ),
    );
    ctx.push_runtime_fn(name, &["finder", "input", "repl"], body);
}

impl LowerCtx {
    pub(super) fn push_runtime_fn(&mut self, name: &str, params: &[&str], body: FrontendExpr) {
        if self.funcs.iter().any(|f| f.name == name) {
            return;
        }
        self.funcs.push(super::simple_fn(
            name.to_owned(),
            false,
            params.iter().map(|s| (*s).to_owned()).collect(),
            body,
        ));
    }

    /// Lower `Pattern.compile(literal)` or `java.util.regex.Pattern.compile(literal)`.
    pub(super) fn compile_pattern(
        &mut self,
        node: &CstNode,
        args: &[TypedExpr],
    ) -> Result<TypedExpr, String> {
        let [arg] = args else {
            return Err(error_at(node, "unsupported overload of `Pattern.compile`"));
        };
        let FrontendExpr::StrLit(pattern) = &arg.expr else {
            return Err(error_at(
                node,
                "unsupported dynamic pattern in `Pattern.compile`",
            ));
        };
        self.compile_pattern_str(node, pattern, false)
    }

    /// Lower `s.matches(literal)` as an anchored full-string regex match.
    pub(super) fn string_matches(
        &mut self,
        node: &CstNode,
        recv: TypedExpr,
        args: &[TypedExpr],
    ) -> Result<TypedExpr, String> {
        let [arg] = args else {
            return Err(error_at(node, "unsupported overload of `String.matches`"));
        };
        let FrontendExpr::StrLit(pattern) = &arg.expr else {
            return Err(error_at(
                node,
                "unsupported dynamic pattern in `String.matches`",
            ));
        };
        let compiled = self.compile_pattern_str(node, pattern, true)?;
        let sv = self.fresh.fresh("_rxs");
        let call = call_closure(compiled.expr, vec![var(&sv), int(0)]);
        let [ok, ms, me, slots] = ["_rxok", "_rxms", "_rxme", "_rxsl"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            call,
            vec![FrontendAlt {
                tag: TAG_TUPLE4,
                ctor_name: "_Tuple4".to_owned(),
                bindings: vec![ok.clone(), ms, me, slots],
                body: var(&ok),
            }],
            None,
        );
        Ok(TypedExpr::boolean(let_in(sv, recv.expr, body)))
    }

    fn compile_pattern_str(
        &mut self,
        node: &CstNode,
        pattern: &str,
        anchored: bool,
    ) -> Result<TypedExpr, String> {
        let (parsed_ast, n_groups) = Parser::new(pattern)
            .parse()
            .map_err(|e| error_at(node, &e))?;
        let ast = if anchored {
            Ast::Seq(vec![Ast::AnchorStart, parsed_ast, Ast::AnchorEnd])
        } else {
            parsed_ast
        };
        let (insts, entry) = Compiler::compile(&ast).map_err(|e| error_at(node, &e))?;
        let hash =
            mimoid_lang_common::ir::ctor_hash(&format!("regex:{}:{pattern}", u8::from(anchored)));
        let find_sym = format!("__mimoid_scala_regex_{hash:08x}");
        emit_pattern_finder(self, &find_sym, &insts, entry, n_groups);
        let sv = self.fresh.fresh("_rxs");
        let fv = self.fresh.fresh("_rxfrom");
        let clo = self.lift_closure(
            vec![sv.clone(), fv.clone()],
            app(find_sym, vec![var(&sv), var(&fv)]),
            &BTreeSet::new(),
        );
        Ok(TypedExpr::scalar(clo).with_ty(Ty::Con("Pattern".to_owned())))
    }

    /// Lower `pattern.matcher(input)`.
    pub(super) fn pattern_matcher(&mut self, recv: TypedExpr, input: TypedExpr) -> TypedExpr {
        TypedExpr::scalar(make_con(TAG_TUPLE2, "_Tuple2", vec![recv.expr, input.expr]))
            .with_ty(Ty::Con("Matcher".to_owned()))
    }

    /// Lower `matcher.replaceAll(repl)`.
    pub(super) fn matcher_replace_all(&mut self, recv: TypedExpr, repl: TypedExpr) -> TypedExpr {
        let helper = "__mimoid_scala_regex_replace_all";
        emit_replace_all_helper(self, helper);
        let [fv, iv] = ["_rxfind", "_rxin"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![fv.clone(), iv.clone()],
                body: app(helper, vec![var(&fv), var(&iv), repl.expr]),
            }],
            None,
        );
        TypedExpr::text(body)
    }

    /// Lower `matcher.find()`.
    pub(super) fn matcher_find(&mut self, recv: TypedExpr) -> TypedExpr {
        let [fv, iv] = ["_rxfind", "_rxin"].map(|n| self.fresh.fresh(n));
        let [ok, ms, me, slots] = ["_rxok", "_rxms", "_rxme", "_rxsl"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![fv.clone(), iv.clone()],
                body: case_expr(
                    call_closure(var(&fv), vec![var(&iv), int(0)]),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE4,
                        ctor_name: "_Tuple4".to_owned(),
                        bindings: vec![ok.clone(), ms, me, slots],
                        body: var(&ok),
                    }],
                    None,
                ),
            }],
            None,
        );
        TypedExpr::boolean(body)
    }

    /// Lower `matcher.matches()`.
    pub(super) fn matcher_matches(&mut self, recv: TypedExpr) -> TypedExpr {
        let [fv, iv] = ["_rxfind", "_rxin"].map(|n| self.fresh.fresh(n));
        let [ok, ms, me, slots] = ["_rxok", "_rxms", "_rxme", "_rxsl"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE2,
                ctor_name: "_Tuple2".to_owned(),
                bindings: vec![fv.clone(), iv.clone()],
                body: case_expr(
                    call_closure(var(&fv), vec![var(&iv), int(0)]),
                    vec![FrontendAlt {
                        tag: TAG_TUPLE4,
                        ctor_name: "_Tuple4".to_owned(),
                        bindings: vec![ok.clone(), ms.clone(), me.clone(), slots],
                        body: and_e(
                            var(&ok),
                            and_e(
                                p2(P::Eq, var(&ms), int(0)),
                                p2(P::Eq, var(&me), p1(P::StrLen, var(&iv))),
                            ),
                        ),
                    }],
                    None,
                ),
            }],
            None,
        );
        TypedExpr::boolean(body)
    }
}
