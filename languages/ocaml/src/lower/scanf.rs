//! Static OCaml input formats used by Dream's HTTP date parser.

use super::*;

pub(super) const FAILURE: &str = "Scanf.Scan_failure";

#[derive(Clone, Copy)]
enum Step {
    Byte(u8),
    Space,
    String,
    Alpha,
    Unsigned(i64),
    Signed(u32),
    End,
}

fn parse(mut format: &[u8]) -> Option<Vec<Step>> {
    let mut steps = Vec::new();
    while let Some((&first, tail)) = format.split_first() {
        let (step, remaining) = match first {
            b'%' => [
                (&b"[A-Za-z]"[..], Step::Alpha),
                (b"3s", Step::String),
                (b"2u", Step::Unsigned(2)),
                (b"4u", Step::Unsigned(4)),
                (b"Ld", Step::Signed(64)),
                (b"ld", Step::Signed(32)),
                (b"nd", Step::Signed(64)),
                (b"!", Step::End),
            ]
            .into_iter()
            .find_map(|(prefix, step)| Some((step, tail.strip_prefix(prefix)?)))?,
            b' ' => (Step::Space, tail),
            b'!'..=b'~' => (Step::Byte(first), tail),
            _ => return None,
        };
        steps.push(step);
        format = remaining;
    }
    Some(steps)
}

fn bin(op: PrimOp, left: FrontendExpr, right: FrontendExpr) -> FrontendExpr {
    prim(op, vec![left, right])
}

fn equal(byte: &FrontendExpr, expected: u8) -> FrontendExpr {
    bin(PrimOp::Eq, byte.clone(), int(i64::from(expected)))
}

fn in_range(byte: &FrontendExpr, low: u8, high: u8) -> FrontendExpr {
    if_else(
        bin(PrimOp::Ge, byte.clone(), int(i64::from(low))),
        bin(PrimOp::Le, byte.clone(), int(i64::from(high))),
        bool_lit(false),
    )
}

fn whitespace(byte: &FrontendExpr) -> FrontendExpr {
    [b' ', b'\t', b'\r', b'\n']
        .into_iter()
        .rev()
        .fold(bool_lit(false), |rest, c| {
            if_else(equal(byte, c), bool_lit(true), rest)
        })
}

struct Scan<'a> {
    fresh: &'a mut Fresh,
    input: String,
    length: String,
    position: String,
}

impl Scan<'_> {
    fn position(&self) -> FrontendExpr {
        prim(PrimOp::RefGet, vec![var(&self.position)])
    }

    fn has_byte(&self) -> FrontendExpr {
        bin(PrimOp::Lt, self.position(), var(&self.length))
    }

    fn byte(&self) -> FrontendExpr {
        bin(PrimOp::StrByteAt, var(&self.input), self.position())
    }

    fn advance(&self) -> FrontendExpr {
        bin(
            PrimOp::RefSet,
            var(&self.position),
            bin(PrimOp::Add, self.position(), int(1)),
        )
    }

    fn failure(&self, reason: &str) -> FrontendExpr {
        let position = prim(PrimOp::IntToStr, vec![self.position()]);
        let message = bin(
            PrimOp::Append,
            bin(PrimOp::Append, str_lit("at byte "), position),
            str_lit(format!(": {reason}")),
        );
        throw_expr(make_con(ctor_hash(FAILURE), FAILURE, vec![message]))
    }

    fn consume_byte(&self, expected: u8) -> FrontendExpr {
        if_else(
            self.has_byte(),
            if_else(
                equal(&self.byte(), expected),
                self.advance(),
                self.failure("literal mismatch"),
            ),
            externs::raise_predef("End_of_file", vec![]),
        )
    }

    fn consume_run(
        &mut self,
        limit: Option<FrontendExpr>,
        take: impl FnOnce(&FrontendExpr) -> FrontendExpr,
        body: FrontendExpr,
    ) -> FrontendExpr {
        let byte = self.fresh.fresh("_scan_test_byte");
        let accept = let_in(byte.clone(), self.byte(), take(&var(&byte)));
        let accept = if_else(self.has_byte(), accept, bool_lit(false));
        let accept = match limit {
            Some(limit) => if_else(
                bin(PrimOp::Lt, self.position(), limit),
                accept,
                bool_lit(false),
            ),
            None => accept,
        };
        while_loop(accept, body)
    }

    fn string(&mut self, alpha: bool) -> FrontendExpr {
        let start = self.fresh.fresh("_scan_start");
        let limit = (!alpha).then(|| bin(PrimOp::Add, var(&start), int(3)));
        let run = self.consume_run(
            limit,
            |byte| {
                if alpha {
                    if_else(
                        in_range(byte, b'A', b'Z'),
                        bool_lit(true),
                        in_range(byte, b'a', b'z'),
                    )
                } else {
                    if_else(whitespace(byte), bool_lit(false), bool_lit(true))
                }
            },
            self.advance(),
        );
        let len = bin(PrimOp::Sub, self.position(), var(&start));
        let slice = prim(PrimOp::StrSlice, vec![var(&self.input), var(&start), len]);
        let_in(
            start,
            self.position(),
            let_in(self.fresh.fresh("_scan_run"), run, slice),
        )
    }

    fn unsigned(&mut self, width: i64) -> FrontendExpr {
        let limit = self.fresh.fresh("_scan_limit");
        let value = self.fresh.fresh("_scan_value");
        let get = || prim(PrimOp::RefGet, vec![var(&value)]);
        let digit = self.fresh.fresh("_scan_digit");
        let accumulate = bin(
            PrimOp::RefSet,
            var(&value),
            bin(
                PrimOp::Add,
                bin(PrimOp::Mul, get(), int(10)),
                bin(PrimOp::Sub, var(&digit), int(i64::from(b'0'))),
            ),
        );
        let iteration = let_in(
            digit.clone(),
            self.byte(),
            let_in(
                self.fresh.fresh("_scan_accumulate"),
                if_else(equal(&var(&digit), b'_'), unit(), accumulate),
                self.advance(),
            ),
        );
        let run = self.consume_run(
            Some(var(&limit)),
            |byte| {
                if_else(
                    in_range(byte, b'0', b'9'),
                    bool_lit(true),
                    equal(byte, b'_'),
                )
            },
            iteration,
        );
        let scan = let_in(
            limit,
            bin(PrimOp::Add, self.position(), int(width)),
            let_in(
                value.clone(),
                prim(PrimOp::RefNew, vec![int(0)]),
                let_in(self.fresh.fresh("_scan_run"), run, get()),
            ),
        );
        if_else(
            self.has_byte(),
            if_else(
                in_range(&self.byte(), b'0', b'9'),
                scan,
                self.failure("expected an unsigned decimal digit"),
            ),
            externs::raise_predef("End_of_file", vec![]),
        )
    }

    fn signed(&mut self, bits: u32) -> FrontendExpr {
        let negative = self.fresh.fresh("_scan_neg");
        let value = self.fresh.fresh("_scan_value");
        let get = || prim(PrimOp::RefGet, vec![var(&value)]);
        let digit = self.fresh.fresh("_scan_digit");
        let sign_check = if_else(
            equal(&self.byte(), b'-'),
            let_in(
                self.fresh.fresh("_scan_mark_neg"),
                bin(PrimOp::RefSet, var(&negative), bool_lit(true)),
                self.advance(),
            ),
            if_else(equal(&self.byte(), b'+'), self.advance(), unit()),
        );
        let accumulate = bin(
            PrimOp::RefSet,
            var(&value),
            bin(
                PrimOp::Add,
                bin(PrimOp::Mul, get(), int(10)),
                bin(PrimOp::Sub, var(&digit), int(i64::from(b'0'))),
            ),
        );
        let iteration = let_in(
            digit.clone(),
            self.byte(),
            let_in(
                self.fresh.fresh("_scan_accumulate"),
                if_else(equal(&var(&digit), b'_'), unit(), accumulate),
                self.advance(),
            ),
        );
        let run = self.consume_run(
            None,
            |byte| {
                if_else(
                    in_range(byte, b'0', b'9'),
                    bool_lit(true),
                    equal(byte, b'_'),
                )
            },
            iteration,
        );
        let signed = if_else(
            prim(PrimOp::RefGet, vec![var(&negative)]),
            prim(PrimOp::Neg, vec![get()]),
            get(),
        );
        let result = if bits == 32 {
            bin(PrimOp::AShr, bin(PrimOp::Shl, signed, int(32)), int(32))
        } else {
            signed
        };
        let digits = if_else(
            self.has_byte(),
            if_else(
                in_range(&self.byte(), b'0', b'9'),
                let_in(self.fresh.fresh("_scan_run"), run, result),
                self.failure("expected a decimal digit"),
            ),
            externs::raise_predef("End_of_file", vec![]),
        );
        let_in(
            negative.clone(),
            prim(PrimOp::RefNew, vec![bool_lit(false)]),
            let_in(
                value.clone(),
                prim(PrimOp::RefNew, vec![int(0)]),
                if_else(
                    self.has_byte(),
                    let_in(self.fresh.fresh("_scan_sign"), sign_check, digits),
                    externs::raise_predef("End_of_file", vec![]),
                ),
            ),
        )
    }

    fn step(&mut self, step: Step) -> (FrontendExpr, bool) {
        match step {
            Step::Byte(c) => (self.consume_byte(c), false),
            Step::Space => (self.consume_run(None, whitespace, self.advance()), false),
            Step::String => (self.string(false), true),
            Step::Alpha => (self.string(true), true),
            Step::Unsigned(width) => (self.unsigned(width), true),
            Step::Signed(bits) => (self.signed(bits), true),
            Step::End => (
                if_else(
                    self.has_byte(),
                    self.failure("expected end of input"),
                    unit(),
                ),
                false,
            ),
        }
    }
}

impl LowerCtx {
    pub(super) fn lower_static_scan(
        &mut self,
        args: &[TypedExpr],
        at: Pos,
    ) -> Result<TypedExpr, String> {
        let [input, format, continuation] = args else {
            return Err(format!(
                "{}:{}: Scanf.sscanf requires three arguments",
                at.line, at.column
            ));
        };
        let format = self.resolve_static_format(&format.expr).ok_or_else(|| {
            format!(
                "{}:{}: unsupported dynamic format string in `Scanf.sscanf`",
                at.line, at.column
            )
        })?;
        let steps = parse(format.as_bytes()).ok_or_else(|| {
            format!(
                "{}:{}: unsupported format `{format}` in `Scanf.sscanf`",
                at.line, at.column
            )
        })?;
        let callback = self.fresh.fresh("_scan_callback");
        let input_name = self.fresh.fresh("_scan_input");
        let length = self.fresh.fresh("_scan_length");
        let position = self.fresh.fresh("_scan_position");
        let mut scan = Scan {
            fresh: &mut self.fresh,
            input: input_name.clone(),
            length: length.clone(),
            position: position.clone(),
        };
        let mut values = Vec::new();
        let bounds: Vec<_> = steps
            .into_iter()
            .map(|step| {
                let (expr, value) = scan.step(step);
                let name = scan.fresh.fresh("_scan_step");
                if value {
                    values.push(var(&name));
                }
                (name, expr)
            })
            .collect();
        let success = if values.is_empty() {
            var(&callback)
        } else {
            call_closure(var(&callback), values)
        };
        let body = bounds
            .into_iter()
            .rfold(success, |body, (name, expr)| let_in(name, expr, body));
        Ok(TypedExpr::scalar(let_in(
            callback,
            continuation.expr.clone(),
            let_in(
                input_name.clone(),
                input.expr.clone(),
                let_in(
                    length,
                    prim(PrimOp::StrLen, vec![var(&input_name)]),
                    let_in(position, prim(PrimOp::RefNew, vec![int(0)]), body),
                ),
            ),
        )))
    }
}
