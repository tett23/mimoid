//! Compile-time Thompson NFA subset for `System.Text.RegularExpressions.Regex`.
//!
//! Supported syntax:
//! - Literals, `.`, `^`, `$` (honoring `Multiline` and `Singleline`)
//! - Character classes `[...]` and `[^...]` with single characters, ranges `a-z`, and escapes
//! - Shorthands `\d`, `\D`, `\w`, `\W`, `\s`, `\S` and escaped metacharacters (`\n`, `\r`, `\t`,
//!   `\\`, `\.`, `\*`, `\+`, `\?`, `\^`, `\$`, `\(`, `\)`, `\[`, `\]`, `\|`, `\{`, `\}`)
//! - Quantifiers `*`, `+`, `?`, grouping `(...)`, and alternation `|`
//!
//! Supported `RegexOptions`: `None` (0), `IgnoreCase` (1, ASCII), `Multiline` (2), `Compiled` (8),
//! `Singleline` (16), `CultureInvariant` (512), `NonBacktracking` (1024).
//!
//! Unsupported options or pattern syntax (such as `{m,n}`, lazy quantifiers, backreferences,
//! lookarounds, or dynamic non-literal patterns) are rejected with an explicit error.

use super::exceptions;
use super::{LowerCtx, TAG_TUPLE2, TAG_TUPLE3, TAG_TUPLE4, TypedExpr, case_expr, error_at};
use crate::typeck::{BOOL, INT, REGEX, REGEX_MATCH, STRING};
use mimoid::frontend_ir::{FrontendAlt, FrontendExpr, PrimOp as P};
use mimoid_lang_common::ir::{
    app, bool_lit, call_closure, if_else, int, let_in, make_con, p1, p2, prim, str_lit, var,
    while_loop,
};
use mimoid_lang_common::peghs::CstNode;
use mimoid_lang_common::types::Ty;
use std::collections::BTreeSet;

const OPT_IGNORE_CASE: i64 = 1;
const OPT_MULTILINE: i64 = 2;
const OPT_COMPILED: i64 = 8;
const OPT_SINGLELINE: i64 = 16;
const OPT_CULTURE_INVARIANT: i64 = 512;
const OPT_NON_BACKTRACKING: i64 = 1024;
const SUPPORTED_OPTS: i64 = OPT_IGNORE_CASE
    | OPT_MULTILINE
    | OPT_COMPILED
    | OPT_SINGLELINE
    | OPT_CULTURE_INVARIANT
    | OPT_NON_BACKTRACKING;

const MAX_NFA_STATES: usize = 256;

#[derive(Clone, Copy)]
struct RegexOpts(i64);

impl RegexOpts {
    fn ignore_case(self) -> bool {
        self.0 & OPT_IGNORE_CASE != 0
    }
    fn multiline(self) -> bool {
        self.0 & OPT_MULTILINE != 0
    }
    fn singleline(self) -> bool {
        self.0 & OPT_SINGLELINE != 0
    }
}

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
}

struct Parser<'a> {
    chars: Vec<char>,
    pos: usize,
    raw: &'a str,
}

impl<'a> Parser<'a> {
    fn new(raw: &'a str) -> Self {
        Self {
            chars: raw.chars().collect(),
            pos: 0,
            raw,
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

    fn parse(mut self) -> Result<Ast, String> {
        let ast = self.parse_alt()?;
        if let Some(c) = self.peek() {
            return Err(format!(
                "unsupported or invalid regex `{}`: unexpected `{c}`",
                self.raw
            ));
        }
        Ok(ast)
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
                let inner = self.parse_alt()?;
                if self.next() != Some(')') {
                    return Err(format!("invalid regex `{}`: unterminated group", self.raw));
                }
                Ok(inner)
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

fn eval_const_int(expr: &FrontendExpr) -> Option<i64> {
    match expr {
        FrontendExpr::IntLit(v) => Some(*v),
        FrontendExpr::Prim { op, args, .. } => match (op, args.as_slice()) {
            (P::BitOr, [l, r]) => Some(eval_const_int(l)? | eval_const_int(r)?),
            (P::BitAnd, [l, r]) => Some(eval_const_int(l)? & eval_const_int(r)?),
            (P::BitXor, [l, r]) => Some(eval_const_int(l)? ^ eval_const_int(r)?),
            (P::Add, [l, r]) => Some(eval_const_int(l)?.wrapping_add(eval_const_int(r)?)),
            _ => None,
        },
        _ => None,
    }
}

fn and_e(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, b, bool_lit(false))
}

fn or_e(a: FrontendExpr, b: FrontendExpr) -> FrontendExpr {
    if_else(a, bool_lit(true), b)
}

fn range_e(cv: &str, lo: u16, hi: u16) -> FrontendExpr {
    and_e(
        p2(P::Ge, var(cv), int(i64::from(lo))),
        p2(P::Le, var(cv), int(i64::from(hi))),
    )
}

fn eq_char_ci(cv: &str, ch: u16, ignore_case: bool) -> FrontendExpr {
    if ignore_case && (65..=90).contains(&ch) {
        or_e(
            p2(P::Eq, var(cv), int(i64::from(ch))),
            p2(P::Eq, var(cv), int(i64::from(ch + 32))),
        )
    } else if ignore_case && (97..=122).contains(&ch) {
        or_e(
            p2(P::Eq, var(cv), int(i64::from(ch))),
            p2(P::Eq, var(cv), int(i64::from(ch - 32))),
        )
    } else {
        p2(P::Eq, var(cv), int(i64::from(ch)))
    }
}

fn range_ci(cv: &str, lo: u16, hi: u16, ignore_case: bool) -> FrontendExpr {
    let base = range_e(cv, lo, hi);
    if !ignore_case {
        return base;
    }
    let up_lo = lo.max(65);
    let up_hi = hi.min(90);
    let low_lo = lo.max(97);
    let low_hi = hi.min(122);
    let mut expr = base;
    if up_lo <= up_hi {
        expr = or_e(expr, range_e(cv, up_lo + 32, up_hi + 32));
    }
    if low_lo <= low_hi {
        expr = or_e(expr, range_e(cv, low_lo - 32, low_hi - 32));
    }
    expr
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
        Shorthand::NonDigit => if_else(is_digit(), bool_lit(false), bool_lit(true)),
        Shorthand::Word => is_word(),
        Shorthand::NonWord => if_else(is_word(), bool_lit(false), bool_lit(true)),
        Shorthand::Space => is_space(),
        Shorthand::NonSpace => if_else(is_space(), bool_lit(false), bool_lit(true)),
    }
}

fn matcher_cond(cv: &str, m: &Matcher, opts: RegexOpts) -> FrontendExpr {
    match m {
        Matcher::Literal(ch) => eq_char_ci(cv, *ch, opts.ignore_case()),
        Matcher::Dot => {
            if opts.singleline() {
                bool_lit(true)
            } else {
                p2(P::Ne, var(cv), int(b'\n' as i64))
            }
        }
        Matcher::Shorthand(s) => shorthand_cond(cv, *s),
        Matcher::Class { negated, items } => {
            let mut acc = bool_lit(false);
            for item in items {
                let cond = match item {
                    ClassItem::Single(ch) => eq_char_ci(cv, *ch, opts.ignore_case()),
                    ClassItem::Range(lo, hi) => range_ci(cv, *lo, *hi, opts.ignore_case()),
                    ClassItem::Shorthand(s) => shorthand_cond(cv, *s),
                };
                acc = or_e(acc, cond);
            }
            if *negated {
                if_else(acc, bool_lit(false), bool_lit(true))
            } else {
                acc
            }
        }
    }
}

fn emit_seq(stmts: Vec<FrontendExpr>, tail: FrontendExpr) -> FrontendExpr {
    stmts
        .into_iter()
        .rev()
        .fold(tail, |acc, s| let_in("_", s, acc))
}

fn arr_set(arr: FrontendExpr, idx: FrontendExpr, val: FrontendExpr) -> FrontendExpr {
    prim(P::ArraySet, vec![arr, idx, val])
}

fn emit_regex_null_check(sv: &str, body: FrontendExpr) -> FrontendExpr {
    let err = exceptions::raise(
        "System.ArgumentNullException",
        str_lit("Value cannot be null. (Parameter 'input')"),
    );
    if_else(LowerCtx::is_null_str(sv), err, body)
}

impl LowerCtx {
    /// Lower `Regex(pattern)` or `Regex(pattern, options)` for compile-time literal patterns.
    pub(super) fn new_regex(
        &mut self,
        node: &CstNode,
        args: Vec<TypedExpr>,
    ) -> Result<TypedExpr, String> {
        let (pattern, opts_i64) = match args.as_slice() {
            [arg] => match &arg.expr {
                FrontendExpr::StrLit(s) => (s.clone(), 0),
                FrontendExpr::MakeCon {
                    tag: TAG_TUPLE2,
                    fields,
                    ..
                } if fields.len() == 2 => {
                    let FrontendExpr::StrLit(s) = &fields[0] else {
                        return Err(error_at(node, "unsupported dynamic pattern in `Regex`"));
                    };
                    let Some(opts) = eval_const_int(&fields[1]) else {
                        return Err(error_at(node, "unsupported dynamic options in `Regex`"));
                    };
                    (s.clone(), opts)
                }
                _ => return Err(error_at(node, "unsupported dynamic pattern in `Regex`")),
            },
            _ => return Err(error_at(node, "unsupported call of `Regex`")),
        };
        if opts_i64 & !SUPPORTED_OPTS != 0 {
            return Err(error_at(
                node,
                &format!("unsupported `RegexOptions` flags `{opts_i64}` in `Regex`"),
            ));
        }
        let opts = RegexOpts(opts_i64);
        let ast = Parser::new(&pattern)
            .parse()
            .map_err(|e| error_at(node, &e))?;
        let (insts, entry) = Compiler::compile(&ast).map_err(|e| error_at(node, &e))?;
        let n_states = insts.len();
        let anchored_start =
            matches!(insts.get(entry), Some(Inst::AnchorStart(_))) && !opts.multiline();

        let key = format!("regex_{opts_i64}_{pattern}");
        let find_sym = self.runtime(&key, |ctx, name| {
            // `close(s, len, pos, arr, accept_ref)` computes epsilon closure at `pos`.
            let close_name = format!("{name}__close");
            let mut close_body = bool_lit(false);
            for (q, inst) in insts.iter().enumerate().rev() {
                let step = match inst {
                    Inst::Accept => let_in(
                        "_",
                        p2(P::RefSet, var("acc"), bool_lit(true)),
                        bool_lit(false),
                    ),
                    Inst::Char(..) => bool_lit(false),
                    Inst::AnchorStart(next) => {
                        let at_start = if opts.multiline() {
                            or_e(
                                p2(P::Eq, var("pos"), int(0)),
                                p2(
                                    P::Eq,
                                    p2(P::StrByteAt, var("s"), p2(P::Sub, var("pos"), int(1))),
                                    int(b'\n' as i64),
                                ),
                            )
                        } else {
                            p2(P::Eq, var("pos"), int(0))
                        };
                        if_else(
                            at_start,
                            arr_set(var("st"), int(*next as i64), bool_lit(true)),
                            bool_lit(false),
                        )
                    }
                    Inst::AnchorEnd(next) => {
                        let at_end = if opts.multiline() {
                            or_e(
                                p2(P::Eq, var("pos"), var("len")),
                                p2(
                                    P::Eq,
                                    p2(P::StrByteAt, var("s"), var("pos")),
                                    int(b'\n' as i64),
                                ),
                            )
                        } else {
                            p2(P::Eq, var("pos"), var("len"))
                        };
                        if_else(
                            at_end,
                            arr_set(var("st"), int(*next as i64), bool_lit(true)),
                            bool_lit(false),
                        )
                    }
                    Inst::Jump(next) => arr_set(var("st"), int(*next as i64), bool_lit(true)),
                    Inst::Split(a, b) => {
                        let sa = let_in(
                            "ca",
                            p2(P::ArrayGet, var("st"), int(*a as i64)),
                            if_else(
                                var("ca"),
                                bool_lit(false),
                                let_in(
                                    "_",
                                    arr_set(var("st"), int(*a as i64), bool_lit(true)),
                                    bool_lit(true),
                                ),
                            ),
                        );
                        let sb = let_in(
                            "cb",
                            p2(P::ArrayGet, var("st"), int(*b as i64)),
                            if_else(
                                var("cb"),
                                bool_lit(false),
                                let_in(
                                    "_",
                                    arr_set(var("st"), int(*b as i64), bool_lit(true)),
                                    bool_lit(true),
                                ),
                            ),
                        );
                        let_in("ra", sa, let_in("rb", sb, or_e(var("ra"), var("rb"))))
                    }
                };
                let handle = if_else(
                    p2(P::ArrayGet, var("st"), int(q as i64)),
                    if_else(
                        p2(P::ArrayGet, var("vis"), int(q as i64)),
                        bool_lit(false),
                        let_in(
                            "_",
                            arr_set(var("vis"), int(q as i64), bool_lit(true)),
                            match inst {
                                Inst::Accept | Inst::Char(..) => step,
                                Inst::AnchorStart(n) | Inst::AnchorEnd(n) | Inst::Jump(n) => {
                                    let_in(
                                        "was",
                                        p2(P::ArrayGet, var("st"), int(*n as i64)),
                                        let_in(
                                            "_",
                                            step,
                                            if_else(
                                                var("was"),
                                                bool_lit(false),
                                                p2(P::ArrayGet, var("st"), int(*n as i64)),
                                            ),
                                        ),
                                    )
                                }
                                Inst::Split(..) => step,
                            },
                        ),
                    ),
                    bool_lit(false),
                );
                close_body = let_in("ch", handle, or_e(var("ch"), close_body));
            }
            let close_loop = let_in(
                "vis",
                p2(P::ArrayNew, int(n_states as i64), bool_lit(false)),
                let_in(
                    "changed",
                    p1(P::RefNew, bool_lit(true)),
                    let_in(
                        "_",
                        while_loop(
                            p1(P::RefGet, var("changed")),
                            emit_seq(
                                vec![p2(P::RefSet, var("changed"), bool_lit(false))],
                                let_in(
                                    "any",
                                    let_in("ch", bool_lit(false), close_body),
                                    p2(P::RefSet, var("changed"), var("any")),
                                ),
                            ),
                        ),
                        p1(P::RefGet, var("acc")),
                    ),
                ),
            );
            ctx.define(&close_name, &["s", "len", "pos", "st", "acc"], close_loop);

            // Transition helper: given `c`, populates `nxt` from `cur`.
            let mut step_stmts = Vec::new();
            for (q, inst) in insts.iter().enumerate() {
                if let Inst::Char(m, next) = inst {
                    let cond = matcher_cond("c", m, opts);
                    step_stmts.push(if_else(
                        p2(P::ArrayGet, var("cur"), int(q as i64)),
                        if_else(
                            cond,
                            let_in(
                                "_",
                                arr_set(var("nxt"), int(*next as i64), bool_lit(true)),
                                p2(P::RefSet, var("alive"), bool_lit(true)),
                            ),
                            bool_lit(false),
                        ),
                        bool_lit(false),
                    ));
                }
            }

            let clear_arr = |arr_name: &str| {
                let mut stmts = Vec::with_capacity(n_states);
                for q in 0..n_states {
                    stmts.push(arr_set(var(arr_name), int(q as i64), bool_lit(false)));
                }
                stmts
            };
            let copy_nxt_to_cur = || {
                let mut stmts = Vec::with_capacity(n_states);
                for q in 0..n_states {
                    stmts.push(arr_set(
                        var("cur"),
                        int(q as i64),
                        p2(P::ArrayGet, var("nxt"), int(q as i64)),
                    ));
                }
                stmts
            };

            let try_at = let_in(
                "cur",
                p2(P::ArrayNew, int(n_states as i64), bool_lit(false)),
                let_in(
                    "nxt",
                    p2(P::ArrayNew, int(n_states as i64), bool_lit(false)),
                    let_in(
                        "acc",
                        p1(P::RefNew, bool_lit(false)),
                        let_in(
                            "best",
                            p1(P::RefNew, int(-1)),
                            let_in(
                                "pos",
                                p1(P::RefNew, var("st")),
                                let_in(
                                    "go",
                                    p1(P::RefNew, bool_lit(true)),
                                    emit_seq(
                                        vec![
                                            arr_set(var("cur"), int(entry as i64), bool_lit(true)),
                                            if_else(
                                                app(
                                                    &close_name,
                                                    vec![
                                                        var("s"),
                                                        var("len"),
                                                        var("st"),
                                                        var("cur"),
                                                        var("acc"),
                                                    ],
                                                ),
                                                p2(P::RefSet, var("best"), var("st")),
                                                bool_lit(false),
                                            ),
                                            while_loop(
                                                and_e(
                                                    p1(P::RefGet, var("go")),
                                                    p2(
                                                        P::Lt,
                                                        p1(P::RefGet, var("pos")),
                                                        var("len"),
                                                    ),
                                                ),
                                                let_in(
                                                    "p",
                                                    p1(P::RefGet, var("pos")),
                                                    let_in(
                                                        "c",
                                                        p2(P::StrByteAt, var("s"), var("p")),
                                                        let_in(
                                                            "alive",
                                                            p1(P::RefNew, bool_lit(false)),
                                                            emit_seq(
                                                                clear_arr("nxt")
                                                                    .into_iter()
                                                                    .chain(step_stmts.clone())
                                                                    .collect(),
                                                                if_else(
                                                                    p1(P::RefGet, var("alive")),
                                                                    emit_seq(
                                                                        copy_nxt_to_cur()
                                                                            .into_iter()
                                                                            .chain([
                                                                                p2(
                                                                                    P::RefSet,
                                                                                    var("acc"),
                                                                                    bool_lit(false),
                                                                                ),
                                                                                p2(
                                                                                    P::RefSet,
                                                                                    var("pos"),
                                                                                    p2(
                                                                                        P::Add,
                                                                                        var("p"),
                                                                                        int(1),
                                                                                    ),
                                                                                ),
                                                                            ])
                                                                            .collect(),
                                                                        if_else(
                                                                            app(
                                                                                &close_name,
                                                                                vec![
                                                                                    var("s"),
                                                                                    var("len"),
                                                                                    p1(
                                                                                        P::RefGet,
                                                                                        var("pos"),
                                                                                    ),
                                                                                    var("cur"),
                                                                                    var("acc"),
                                                                                ],
                                                                            ),
                                                                            p2(
                                                                                P::RefSet,
                                                                                var("best"),
                                                                                p1(
                                                                                    P::RefGet,
                                                                                    var("pos"),
                                                                                ),
                                                                            ),
                                                                            bool_lit(false),
                                                                        ),
                                                                    ),
                                                                    p2(
                                                                        P::RefSet,
                                                                        var("go"),
                                                                        bool_lit(false),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                    ),
                                                ),
                                            ),
                                        ],
                                        p1(P::RefGet, var("best")),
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
                        "start_ref",
                        p1(P::RefNew, var("from")),
                        let_in(
                            "found_s",
                            p1(P::RefNew, int(-1)),
                            let_in(
                                "found_e",
                                p1(P::RefNew, int(-1)),
                                emit_seq(
                                    vec![while_loop(
                                        and_e(
                                            p2(P::Lt, p1(P::RefGet, var("found_s")), int(0)),
                                            p2(
                                                P::Le,
                                                p1(P::RefGet, var("start_ref")),
                                                var("limit"),
                                            ),
                                        ),
                                        let_in(
                                            "st",
                                            p1(P::RefGet, var("start_ref")),
                                            let_in(
                                                "end_pos",
                                                try_at,
                                                if_else(
                                                    p2(P::Ge, var("end_pos"), int(0)),
                                                    emit_seq(
                                                        vec![p2(
                                                            P::RefSet,
                                                            var("found_s"),
                                                            var("st"),
                                                        )],
                                                        p2(
                                                            P::RefSet,
                                                            var("found_e"),
                                                            var("end_pos"),
                                                        ),
                                                    ),
                                                    p2(
                                                        P::RefSet,
                                                        var("start_ref"),
                                                        p2(P::Add, var("st"), int(1)),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    )],
                                    if_else(
                                        p2(P::Ge, p1(P::RefGet, var("found_s")), int(0)),
                                        let_in(
                                            "fs",
                                            p1(P::RefGet, var("found_s")),
                                            make_con(
                                                TAG_TUPLE3,
                                                "_Tuple3",
                                                vec![
                                                    bool_lit(true),
                                                    var("fs"),
                                                    p2(
                                                        P::Sub,
                                                        p1(P::RefGet, var("found_e")),
                                                        var("fs"),
                                                    ),
                                                ],
                                            ),
                                        ),
                                        make_con(
                                            TAG_TUPLE3,
                                            "_Tuple3",
                                            vec![bool_lit(false), int(0), int(0)],
                                        ),
                                    ),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            ctx.define(name, &["s", "from"], body);
        });
        let sv = self.fresh.fresh("_rxs");
        let fv = self.fresh.fresh("_rxfrom");
        let clo = self.lift_closure(
            vec![sv.clone(), fv.clone()],
            app(find_sym, vec![var(&sv), var(&fv)]),
            &BTreeSet::new(),
        );
        Ok(TypedExpr::scalar(clo).of_type(&Ty::con(REGEX)))
    }

    /// `r.IsMatch(input)`.
    pub(super) fn regex_is_match(&mut self, recv: TypedExpr, input: TypedExpr) -> TypedExpr {
        let sv = self.fresh.fresh("_rxs");
        let call = call_closure(recv.expr, vec![var(&sv), int(0)]);
        let [ok, idx, len] = ["_rxok", "_rxi", "_rxl"].map(|n| self.fresh.fresh(n));
        let body = case_expr(
            call,
            vec![FrontendAlt {
                tag: TAG_TUPLE3,
                ctor_name: "_Tuple3".to_owned(),
                bindings: vec![ok.clone(), idx, len],
                body: var(&ok),
            }],
            None,
        );
        TypedExpr::scalar(let_in(
            sv.clone(),
            input.expr,
            emit_regex_null_check(&sv, body),
        ))
        .of_type(&Ty::con(BOOL))
    }

    /// `r.Match(input)`.
    pub(super) fn regex_match(&mut self, recv: TypedExpr, input: TypedExpr) -> TypedExpr {
        let sv = self.fresh.fresh("_rxs");
        let call = call_closure(recv.expr, vec![var(&sv), int(0)]);
        let [ok, idx, len] = ["_rxok", "_rxi", "_rxl"].map(|n| self.fresh.fresh(n));
        let val = if_else(
            var(&ok),
            prim(P::StrSlice, vec![var(&sv), var(&idx), var(&len)]),
            str_lit(""),
        );
        let body = case_expr(
            call,
            vec![FrontendAlt {
                tag: TAG_TUPLE3,
                ctor_name: "_Tuple3".to_owned(),
                bindings: vec![ok.clone(), idx.clone(), len.clone()],
                body: make_con(
                    TAG_TUPLE4,
                    "_Tuple4",
                    vec![var(&ok), var(&idx), var(&len), val],
                ),
            }],
            None,
        );
        TypedExpr::scalar(let_in(
            sv.clone(),
            input.expr,
            emit_regex_null_check(&sv, body),
        ))
        .of_type(&Ty::con(REGEX_MATCH))
    }

    /// `m.Success` / `m.Index` / `m.Length` / `m.Value` on a `Regex.Match`.
    pub(super) fn regex_match_member(
        &mut self,
        recv: TypedExpr,
        member: &str,
    ) -> Option<TypedExpr> {
        let (field_idx, ty) = match member {
            "Success" => (0, Ty::con(BOOL)),
            "Index" => (1, Ty::con(INT)),
            "Length" => (2, Ty::con(INT)),
            "Value" => (3, Ty::con(STRING)),
            _ => return None,
        };
        let bindings: Vec<String> = (0..4)
            .map(|i| self.fresh.fresh(&format!("_rxm{i}")))
            .collect();
        let body = var(&bindings[field_idx]);
        let expr = case_expr(
            recv.expr,
            vec![FrontendAlt {
                tag: TAG_TUPLE4,
                ctor_name: "_Tuple4".to_owned(),
                bindings,
                body,
            }],
            None,
        );
        Some(if ty == Ty::con(STRING) {
            TypedExpr::string(expr).of_type(&ty)
        } else {
            TypedExpr::scalar(expr).of_type(&ty)
        })
    }

    /// `r.Replace(input, replacement)`.
    pub(super) fn regex_replace(&mut self, recv: TypedExpr, arg: TypedExpr) -> TypedExpr {
        let helper = self.runtime("regex_replace", |ctx, name| {
            // Unescape `$$` -> `$`, reject any other `$` substitution.
            let unesc = emit_seq(
                vec![],
                let_in(
                    "rlen",
                    p1(P::StrLen, var("repl")),
                    let_in(
                        "i",
                        p1(P::RefNew, int(0)),
                        let_in(
                            "out",
                            p1(P::RefNew, str_lit("")),
                            emit_seq(
                                vec![while_loop(
                                    p2(P::Lt, p1(P::RefGet, var("i")), var("rlen")),
                                    let_in(
                                        "idx",
                                        p1(P::RefGet, var("i")),
                                        let_in(
                                            "ch",
                                            p2(P::StrByteAt, var("repl"), var("idx")),
                                            if_else(
                                                p2(P::Eq, var("ch"), int(b'$' as i64)),
                                                if_else(
                                                    and_e(
                                                        p2(
                                                            P::Lt,
                                                            p2(P::Add, var("idx"), int(1)),
                                                            var("rlen"),
                                                        ),
                                                        p2(
                                                            P::Eq,
                                                            p2(
                                                                P::StrByteAt,
                                                                var("repl"),
                                                                p2(P::Add, var("idx"), int(1)),
                                                            ),
                                                            int(b'$' as i64),
                                                        ),
                                                    ),
                                                    emit_seq(
                                                        vec![p2(
                                                            P::RefSet,
                                                            var("out"),
                                                            p2(
                                                                P::Append,
                                                                p1(P::RefGet, var("out")),
                                                                str_lit("$"),
                                                            ),
                                                        )],
                                                        p2(
                                                            P::RefSet,
                                                            var("i"),
                                                            p2(P::Add, var("idx"), int(2)),
                                                        ),
                                                    ),
                                                    exceptions::raise(
                                                        "System.NotSupportedException",
                                                        str_lit("Regex replacement substitutions are not supported."),
                                                    ),
                                                ),
                                                emit_seq(
                                                    vec![p2(
                                                        P::RefSet,
                                                        var("out"),
                                                        p2(
                                                            P::Append,
                                                            p1(P::RefGet, var("out")),
                                                            prim(
                                                                P::StrSlice,
                                                                vec![var("repl"), var("idx"), int(1)],
                                                            ),
                                                        ),
                                                    )],
                                                    p2(
                                                        P::RefSet,
                                                        var("i"),
                                                        p2(P::Add, var("idx"), int(1)),
                                                    ),
                                                ),
                                            ),
                                        ),
                                    ),
                                )],
                                p1(P::RefGet, var("out")),
                            ),
                        ),
                    ),
                ),
            );
            let replace_loop = let_in(
                "clean_repl",
                unesc,
                let_in(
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
                                        if_else(
                                            p1(P::RefGet, var("done")),
                                            bool_lit(false),
                                            bool_lit(true),
                                        ),
                                        let_in(
                                            "p",
                                            p1(P::RefGet, var("pos")),
                                            case_expr(
                                                call_closure(
                                                    var("finder"),
                                                    vec![var("input"), var("p")],
                                                ),
                                                vec![FrontendAlt {
                                                    tag: TAG_TUPLE3,
                                                    ctor_name: "_Tuple3".to_owned(),
                                                    bindings: vec![
                                                        "ok".to_owned(),
                                                        "mstart".to_owned(),
                                                        "mlen".to_owned(),
                                                    ],
                                                    body: if_else(
                                                        var("ok"),
                                                        emit_seq(
                                                            vec![
                                                                p2(
                                                                    P::RefSet,
                                                                    var("res"),
                                                                    p2(
                                                                        P::Append,
                                                                        p2(
                                                                            P::Append,
                                                                            p1(P::RefGet, var("res")),
                                                                            prim(
                                                                                P::StrSlice,
                                                                                vec![
                                                                                    var("input"),
                                                                                    var("p"),
                                                                                    p2(
                                                                                        P::Sub,
                                                                                        var("mstart"),
                                                                                        var("p"),
                                                                                    ),
                                                                                ],
                                                                            ),
                                                                        ),
                                                                        var("clean_repl"),
                                                                    ),
                                                                ),
                                                            ],
                                                            if_else(
                                                                p2(P::Eq, var("mlen"), int(0)),
                                                                if_else(
                                                                    p2(
                                                                        P::Ge,
                                                                        var("mstart"),
                                                                        var("slen"),
                                                                    ),
                                                                    p2(
                                                                        P::RefSet,
                                                                        var("done"),
                                                                        bool_lit(true),
                                                                    ),
                                                                    emit_seq(
                                                                        vec![p2(
                                                                            P::RefSet,
                                                                            var("res"),
                                                                            p2(
                                                                                P::Append,
                                                                                p1(
                                                                                    P::RefGet,
                                                                                    var("res"),
                                                                                ),
                                                                                prim(
                                                                                    P::StrSlice,
                                                                                    vec![
                                                                                        var("input"),
                                                                                        var("mstart"),
                                                                                        int(1),
                                                                                    ],
                                                                                ),
                                                                            ),
                                                                        )],
                                                                        p2(
                                                                            P::RefSet,
                                                                            var("pos"),
                                                                            p2(
                                                                                P::Add,
                                                                                var("mstart"),
                                                                                int(1),
                                                                            ),
                                                                        ),
                                                                    ),
                                                                ),
                                                                p2(
                                                                    P::RefSet,
                                                                    var("pos"),
                                                                    p2(
                                                                        P::Add,
                                                                        var("mstart"),
                                                                        var("mlen"),
                                                                    ),
                                                                ),
                                                            ),
                                                        ),
                                                        emit_seq(
                                                            vec![p2(
                                                                P::RefSet,
                                                                var("res"),
                                                                p2(
                                                                    P::Append,
                                                                    p1(P::RefGet, var("res")),
                                                                    prim(
                                                                        P::StrSlice,
                                                                        vec![
                                                                            var("input"),
                                                                            var("p"),
                                                                            p2(
                                                                                P::Sub,
                                                                                var("slen"),
                                                                                var("p"),
                                                                            ),
                                                                        ],
                                                                    ),
                                                                ),
                                                            )],
                                                            p2(
                                                                P::RefSet,
                                                                var("done"),
                                                                bool_lit(true),
                                                            ),
                                                        ),
                                                    ),
                                                }],
                                                None,
                                            ),
                                        ),
                                    )],
                                    p1(P::RefGet, var("res")),
                                ),
                            ),
                        ),
                    ),
                ),
            );
            let repl_null = exceptions::raise(
                "System.ArgumentNullException",
                str_lit("Value cannot be null. (Parameter 'replacement')"),
            );
            let body = emit_regex_null_check(
                "input",
                if_else(LowerCtx::is_null_str("repl"), repl_null, replace_loop),
            );
            ctx.define(name, &["finder", "input", "repl"], body);
        });
        let [iv, rv] = ["_rxi", "_rxr"].map(|n| self.fresh.fresh(n));
        let expr = match arg.expr {
            FrontendExpr::MakeCon {
                tag: TAG_TUPLE2,
                ref fields,
                ..
            } if fields.len() == 2 => app(
                helper,
                vec![recv.expr, fields[0].clone(), fields[1].clone()],
            ),
            other => case_expr(
                other,
                vec![FrontendAlt {
                    tag: TAG_TUPLE2,
                    ctor_name: "_Tuple2".to_owned(),
                    bindings: vec![iv.clone(), rv.clone()],
                    body: app(helper, vec![recv.expr, var(&iv), var(&rv)]),
                }],
                None,
            ),
        };
        TypedExpr::string(expr).of_type(&Ty::con(STRING))
    }
}
