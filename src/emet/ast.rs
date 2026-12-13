use crate::json::{JsonValue, parse_json};
use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AstError {
    pub message: String,
}

impl AstError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self {
            message: msg.into(),
        }
    }
}

impl fmt::Display for AstError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for AstError {}

#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub decls: Vec<Decl>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TyParam {
    pub name: String,
    pub ty: Option<TypeExpr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Constraint {
    pub class_name: String,
    pub args: Vec<TypeExpr>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TypeExpr {
    Var(String),
    Con {
        name: String,
        args: Vec<TypeExpr>,
    },
    Fun {
        from: Box<TypeExpr>,
        to: Box<TypeExpr>,
    },
    Pi {
        name: String,
        param_ty: Box<TypeExpr>,
        ret_ty: Box<TypeExpr>,
    },
    Refine {
        name: String,
        base: Box<TypeExpr>,
        pred: Box<Expr>,
    },
    Tuple(Vec<TypeExpr>),
    Named {
        name: String,
        ty: Box<TypeExpr>,
    },
    Expr(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldDecl {
    pub name: Option<String>,
    pub ty: TypeExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConDecl {
    pub name: String,
    pub fields: Vec<FieldDecl>,
    pub ret: Option<TypeExpr>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodSig {
    pub name: String,
    pub ty: TypeExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Decl {
    Import {
        path: String,
    },
    Data {
        is_pub: bool,
        name: String,
        params: Vec<TyParam>,
        ctors: Vec<ConDecl>,
    },
    TypeAlias {
        is_pub: bool,
        name: String,
        params: Vec<TyParam>,
        ty: TypeExpr,
    },
    Class {
        is_pub: bool,
        name: String,
        params: Vec<TyParam>,
        methods: Vec<MethodSig>,
    },
    Instance {
        class_name: String,
        args: Vec<TypeExpr>,
        constraints: Vec<Constraint>,
        methods: Vec<Equation>,
    },
    Effect {
        is_pub: bool,
        name: String,
        params: Vec<TyParam>,
        ops: Vec<MethodSig>,
    },
    Sig(Signature),
    Eq(Equation),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub is_pub: bool,
    pub name: String,
    pub constraints: Vec<Constraint>,
    pub ty: TypeExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Equation {
    pub name: String,
    pub pats: Vec<Pat>,
    pub rhs: Rhs,
    pub wheres: Vec<Binding>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Binding {
    Sig(Signature),
    Eq(Equation),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Rhs {
    Plain(Expr),
    Guarded(Vec<GuardBranch>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct GuardBranch {
    pub cond: Option<Expr>,
    pub body: Expr,
    pub wheres: Vec<Binding>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pat {
    Wild,
    Var(String),
    Num(String),
    Str(String),
    Char(String),
    Con {
        module: Option<String>,
        name: String,
        args: Vec<Pat>,
    },
    Cons(Box<Pat>, Box<Pat>),
    List(Vec<Pat>),
    Tuple(Vec<Pat>),
    Rec {
        module: Option<String>,
        name: String,
        fields: Vec<(String, Pat)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Alt {
    pub pat: Pat,
    pub rhs: Rhs,
    pub wheres: Vec<Binding>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HandlerClause {
    pub op: String,
    pub pats: Vec<Pat>,
    pub body: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReturnClause {
    pub pat: Pat,
    pub body: Expr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Var {
        module: Option<String>,
        name: String,
    },
    Con {
        module: Option<String>,
        name: String,
    },
    Num(String),
    Str(String),
    Char(String),
    Symbol(String),
    Neg(Box<Expr>),
    Bin {
        op: String,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    App {
        func: Box<Expr>,
        args: Vec<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then_br: Box<Expr>,
        else_br: Box<Expr>,
    },
    Case {
        scrutinee: Box<Expr>,
        alts: Vec<Alt>,
    },
    List(Vec<Expr>),
    Tuple(Vec<Expr>),
    Rec {
        module: Option<String>,
        name: String,
        fields: Vec<(String, Expr)>,
    },
    Perform {
        eff: Option<String>,
        op: String,
        args: Vec<Expr>,
    },
    Handle {
        body: Box<Expr>,
        handlers: Vec<HandlerClause>,
        ret: Option<Box<ReturnClause>>,
    },
    Resume(Box<Expr>),
    Assume {
        pred: Box<Expr>,
        body: Box<Expr>,
    },
}

pub fn parse_module_json(json: &str) -> Result<Module, AstError> {
    let value = parse_json(json).map_err(|e| AstError::new(e.to_string()))?;
    decode_module(&value)
}

/// Reads one CBOR-encoded Emet AST and checks that the input ends after it.
pub fn parse_module_cbor(input: impl std::io::BufRead) -> Result<Module, AstError> {
    let value = super::cbor::decode(input)?;
    decode_module(&value)
        .map_err(|err| AstError::new(format!("invalid Emet AST in CBOR item at byte 0: {err}")))
}

fn decode_module(value: &JsonValue) -> Result<Module, AstError> {
    let decls_val = req_array(value, "decls")?;
    let mut decls = Vec::with_capacity(decls_val.len());
    for d in decls_val {
        decls.push(decode_decl(d)?);
    }
    Ok(Module { decls })
}

fn req_str<'a>(obj: &'a JsonValue, key: &str) -> Result<&'a str, AstError> {
    obj.get(key)
        .and_then(JsonValue::as_str)
        .ok_or_else(|| AstError::new(format!("missing string field '{key}'")))
}

fn opt_str(obj: &JsonValue, key: &str) -> Result<Option<String>, AstError> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Str(s)) => Ok(Some(s.clone())),
        _ => Err(AstError::new(format!(
            "field '{key}' must be string or null"
        ))),
    }
}

fn req_bool(obj: &JsonValue, key: &str) -> Result<bool, AstError> {
    obj.get(key)
        .and_then(JsonValue::as_bool)
        .ok_or_else(|| AstError::new(format!("missing bool field '{key}'")))
}

fn req_array<'a>(obj: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], AstError> {
    obj.get(key)
        .and_then(JsonValue::as_array)
        .ok_or_else(|| AstError::new(format!("missing array field '{key}'")))
}

fn opt_array<'a>(obj: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], AstError> {
    match obj.get(key) {
        None | Some(JsonValue::Null) => Ok(&[]),
        Some(JsonValue::Array(xs)) => Ok(xs),
        _ => Err(AstError::new(format!(
            "field '{key}' must be array or null"
        ))),
    }
}

fn decode_ty_param(v: &JsonValue) -> Result<TyParam, AstError> {
    let name = req_str(v, "name")?.to_owned();
    let ty = match v.get("ty") {
        None | Some(JsonValue::Null) => None,
        Some(t) => Some(decode_type(t)?),
    };
    Ok(TyParam { name, ty })
}

fn decode_constraint(v: &JsonValue) -> Result<Constraint, AstError> {
    let class_name = req_str(v, "class")?.to_owned();
    let mut args = Vec::new();
    for a in req_array(v, "args")? {
        args.push(decode_type(a)?);
    }
    Ok(Constraint { class_name, args })
}

fn decode_type(v: &JsonValue) -> Result<TypeExpr, AstError> {
    match req_str(v, "kind")? {
        "var" => Ok(TypeExpr::Var(req_str(v, "name")?.to_owned())),
        "con" => {
            let name = req_str(v, "name")?.to_owned();
            let mut args = Vec::new();
            for a in req_array(v, "args")? {
                args.push(decode_type(a)?);
            }
            Ok(TypeExpr::Con { name, args })
        }
        "fun" => {
            let from = decode_type(
                v.get("from")
                    .ok_or_else(|| AstError::new("missing 'from' in fun type"))?,
            )?;
            let to = decode_type(
                v.get("to")
                    .ok_or_else(|| AstError::new("missing 'to' in fun type"))?,
            )?;
            Ok(TypeExpr::Fun {
                from: Box::new(from),
                to: Box::new(to),
            })
        }
        "pi" => {
            let name = req_str(v, "name")?.to_owned();
            let param_ty = decode_type(
                v.get("param_ty")
                    .ok_or_else(|| AstError::new("missing 'param_ty' in pi type"))?,
            )?;
            let ret_ty = decode_type(
                v.get("ret_ty")
                    .ok_or_else(|| AstError::new("missing 'ret_ty' in pi type"))?,
            )?;
            Ok(TypeExpr::Pi {
                name,
                param_ty: Box::new(param_ty),
                ret_ty: Box::new(ret_ty),
            })
        }
        "refine" => {
            let name = req_str(v, "name")?.to_owned();
            let base = decode_type(
                v.get("base")
                    .ok_or_else(|| AstError::new("missing 'base' in refine type"))?,
            )?;
            let pred = decode_expr(
                v.get("pred")
                    .ok_or_else(|| AstError::new("missing 'pred' in refine type"))?,
            )?;
            Ok(TypeExpr::Refine {
                name,
                base: Box::new(base),
                pred: Box::new(pred),
            })
        }
        "tuple" => {
            let mut elems = Vec::new();
            for e in req_array(v, "elems")? {
                elems.push(decode_type(e)?);
            }
            Ok(TypeExpr::Tuple(elems))
        }
        "named" => {
            let name = req_str(v, "name")?.to_owned();
            let ty = decode_type(
                v.get("ty")
                    .ok_or_else(|| AstError::new("missing 'ty' in named type"))?,
            )?;
            Ok(TypeExpr::Named {
                name,
                ty: Box::new(ty),
            })
        }
        "texpr" => {
            let expr = decode_expr(
                v.get("expr")
                    .ok_or_else(|| AstError::new("missing 'expr' in texpr"))?,
            )?;
            Ok(TypeExpr::Expr(Box::new(expr)))
        }
        other => Err(AstError::new(format!("unknown type kind '{other}'"))),
    }
}

fn decode_decl(v: &JsonValue) -> Result<Decl, AstError> {
    match req_str(v, "kind")? {
        "import" => Ok(Decl::Import {
            path: req_str(v, "path")?.to_owned(),
        }),
        "data" => {
            let is_pub = req_bool(v, "pub")?;
            let name = req_str(v, "name")?.to_owned();
            let mut params = Vec::new();
            for p in req_array(v, "params")? {
                params.push(decode_ty_param(p)?);
            }
            let mut ctors = Vec::new();
            for c in req_array(v, "ctors")? {
                let cname = req_str(c, "name")?.to_owned();
                let mut fields = Vec::new();
                for f in req_array(c, "fields")? {
                    let fname = opt_str(f, "name")?;
                    let fty = decode_type(
                        f.get("ty")
                            .ok_or_else(|| AstError::new("missing field 'ty'"))?,
                    )?;
                    fields.push(FieldDecl {
                        name: fname,
                        ty: fty,
                    });
                }
                let ret = match c.get("ret") {
                    None | Some(JsonValue::Null) => None,
                    Some(t) => Some(decode_type(t)?),
                };
                ctors.push(ConDecl {
                    name: cname,
                    fields,
                    ret,
                });
            }
            Ok(Decl::Data {
                is_pub,
                name,
                params,
                ctors,
            })
        }
        "type" => {
            let is_pub = req_bool(v, "pub")?;
            let name = req_str(v, "name")?.to_owned();
            let mut params = Vec::new();
            for p in req_array(v, "params")? {
                params.push(decode_ty_param(p)?);
            }
            let ty = decode_type(
                v.get("ty")
                    .ok_or_else(|| AstError::new("missing 'ty' in type alias"))?,
            )?;
            Ok(Decl::TypeAlias {
                is_pub,
                name,
                params,
                ty,
            })
        }
        "class" => {
            let is_pub = req_bool(v, "pub")?;
            let name = req_str(v, "name")?.to_owned();
            let mut params = Vec::new();
            for p in req_array(v, "params")? {
                params.push(decode_ty_param(p)?);
            }
            let mut methods = Vec::new();
            for m in req_array(v, "methods")? {
                methods.push(MethodSig {
                    name: req_str(m, "name")?.to_owned(),
                    ty: decode_type(
                        m.get("ty")
                            .ok_or_else(|| AstError::new("missing method 'ty'"))?,
                    )?,
                });
            }
            Ok(Decl::Class {
                is_pub,
                name,
                params,
                methods,
            })
        }
        "instance" => {
            let class_name = req_str(v, "class")?.to_owned();
            let mut args = Vec::new();
            for a in req_array(v, "args")? {
                args.push(decode_type(a)?);
            }
            let mut constraints = Vec::new();
            for c in opt_array(v, "constraints")? {
                constraints.push(decode_constraint(c)?);
            }
            let mut methods = Vec::new();
            for m in req_array(v, "methods")? {
                methods.push(decode_equation(m)?);
            }
            Ok(Decl::Instance {
                class_name,
                args,
                constraints,
                methods,
            })
        }
        "effect" => {
            let is_pub = req_bool(v, "pub")?;
            let name = req_str(v, "name")?.to_owned();
            let mut params = Vec::new();
            for p in req_array(v, "params")? {
                params.push(decode_ty_param(p)?);
            }
            let mut ops = Vec::new();
            for o in req_array(v, "ops")? {
                ops.push(MethodSig {
                    name: req_str(o, "name")?.to_owned(),
                    ty: decode_type(
                        o.get("ty")
                            .ok_or_else(|| AstError::new("missing op 'ty'"))?,
                    )?,
                });
            }
            Ok(Decl::Effect {
                is_pub,
                name,
                params,
                ops,
            })
        }
        "sig" => Ok(Decl::Sig(decode_signature(v)?)),
        "eq" => Ok(Decl::Eq(decode_equation(v)?)),
        other => Err(AstError::new(format!("unknown decl kind '{other}'"))),
    }
}

fn decode_signature(v: &JsonValue) -> Result<Signature, AstError> {
    let is_pub = v.get("pub").and_then(JsonValue::as_bool).unwrap_or(false);
    let name = req_str(v, "name")?.to_owned();
    let mut constraints = Vec::new();
    for c in opt_array(v, "constraints")? {
        constraints.push(decode_constraint(c)?);
    }
    let ty = decode_type(
        v.get("ty")
            .ok_or_else(|| AstError::new("missing 'ty' in signature"))?,
    )?;
    Ok(Signature {
        is_pub,
        name,
        constraints,
        ty,
    })
}

fn decode_equation(v: &JsonValue) -> Result<Equation, AstError> {
    let name = req_str(v, "name")?.to_owned();
    let mut pats = Vec::new();
    for p in req_array(v, "pats")? {
        pats.push(decode_pat(p)?);
    }
    let rhs = decode_rhs(
        v.get("rhs")
            .ok_or_else(|| AstError::new("missing 'rhs' in equation"))?,
    )?;
    let mut wheres = Vec::new();
    for w in opt_array(v, "wheres")? {
        wheres.push(decode_binding(w)?);
    }
    Ok(Equation {
        name,
        pats,
        rhs,
        wheres,
    })
}

fn decode_binding(v: &JsonValue) -> Result<Binding, AstError> {
    match req_str(v, "kind")? {
        "sig" => Ok(Binding::Sig(decode_signature(v)?)),
        "eq" => Ok(Binding::Eq(decode_equation(v)?)),
        other => Err(AstError::new(format!("unknown binding kind '{other}'"))),
    }
}

fn decode_rhs(v: &JsonValue) -> Result<Rhs, AstError> {
    match req_str(v, "kind")? {
        "plain" => Ok(Rhs::Plain(decode_expr(
            v.get("expr")
                .ok_or_else(|| AstError::new("missing 'expr' in plain rhs"))?,
        )?)),
        "guarded" => {
            let mut guards = Vec::new();
            for g in req_array(v, "guards")? {
                let cond = match g.get("cond") {
                    None | Some(JsonValue::Null) => None,
                    Some(c) => Some(decode_expr(c)?),
                };
                let body = decode_expr(
                    g.get("body")
                        .ok_or_else(|| AstError::new("missing 'body' in guard"))?,
                )?;
                let mut wheres = Vec::new();
                for w in opt_array(g, "wheres")? {
                    wheres.push(decode_binding(w)?);
                }
                guards.push(GuardBranch { cond, body, wheres });
            }
            Ok(Rhs::Guarded(guards))
        }
        other => Err(AstError::new(format!("unknown rhs kind '{other}'"))),
    }
}

fn decode_pat(v: &JsonValue) -> Result<Pat, AstError> {
    match req_str(v, "kind")? {
        "wild" => Ok(Pat::Wild),
        "var" => Ok(Pat::Var(req_str(v, "name")?.to_owned())),
        "num" | "int" => {
            let val = match v.get("val") {
                Some(JsonValue::Str(s)) => s.clone(),
                Some(JsonValue::Num(n)) => n.clone(),
                _ => return Err(AstError::new("missing num 'val' in pattern")),
            };
            Ok(Pat::Num(val))
        }
        "str" => Ok(Pat::Str(req_str(v, "val")?.to_owned())),
        "char" => Ok(Pat::Char(req_str(v, "val")?.to_owned())),
        "con" => {
            let module = opt_str(v, "mod")?;
            let name = req_str(v, "name")?.to_owned();
            let mut args = Vec::new();
            for a in opt_array(v, "args")? {
                args.push(decode_pat(a)?);
            }
            Ok(Pat::Con { module, name, args })
        }
        "cons" => {
            let head = decode_pat(
                v.get("head")
                    .ok_or_else(|| AstError::new("missing 'head' in cons pattern"))?,
            )?;
            let tail = decode_pat(
                v.get("tail")
                    .ok_or_else(|| AstError::new("missing 'tail' in cons pattern"))?,
            )?;
            Ok(Pat::Cons(Box::new(head), Box::new(tail)))
        }
        "list" => {
            let mut elems = Vec::new();
            for e in req_array(v, "elems")? {
                elems.push(decode_pat(e)?);
            }
            Ok(Pat::List(elems))
        }
        "tuple" => {
            let mut elems = Vec::new();
            for e in req_array(v, "elems")? {
                elems.push(decode_pat(e)?);
            }
            Ok(Pat::Tuple(elems))
        }
        "rec" => {
            let module = opt_str(v, "mod")?;
            let name = req_str(v, "name")?.to_owned();
            let mut fields = Vec::new();
            for f in req_array(v, "fields")? {
                let k = req_str(f, "name")?.to_owned();
                let p = decode_pat(
                    f.get("pat")
                        .ok_or_else(|| AstError::new("missing 'pat' in rec field"))?,
                )?;
                fields.push((k, p));
            }
            Ok(Pat::Rec {
                module,
                name,
                fields,
            })
        }
        other => Err(AstError::new(format!("unknown pat kind '{other}'"))),
    }
}

fn decode_expr(v: &JsonValue) -> Result<Expr, AstError> {
    match req_str(v, "kind")? {
        "var" => Ok(Expr::Var {
            module: opt_str(v, "mod")?,
            name: req_str(v, "name")?.to_owned(),
        }),
        "con" => Ok(Expr::Con {
            module: opt_str(v, "mod")?,
            name: req_str(v, "name")?.to_owned(),
        }),
        "num" | "int" => {
            let val = match v.get("val") {
                Some(JsonValue::Str(s)) => s.clone(),
                Some(JsonValue::Num(n)) => n.clone(),
                _ => return Err(AstError::new("missing 'val' in num expr")),
            };
            Ok(Expr::Num(val))
        }
        "bool" => {
            let b = req_bool(v, "val")?;
            Ok(Expr::Con {
                module: None,
                name: if b { "True" } else { "False" }.to_owned(),
            })
        }
        "str" => Ok(Expr::Str(req_str(v, "val")?.to_owned())),
        "char" => Ok(Expr::Char(req_str(v, "val")?.to_owned())),
        "symbol" => Ok(Expr::Symbol(req_str(v, "val")?.to_owned())),
        "neg" => Ok(Expr::Neg(Box::new(decode_expr(
            v.get("expr")
                .ok_or_else(|| AstError::new("missing 'expr' in neg"))?,
        )?))),
        "bin" => Ok(Expr::Bin {
            op: req_str(v, "op")?.to_owned(),
            left: Box::new(decode_expr(
                v.get("left")
                    .ok_or_else(|| AstError::new("missing 'left' in bin"))?,
            )?),
            right: Box::new(decode_expr(
                v.get("right")
                    .ok_or_else(|| AstError::new("missing 'right' in bin"))?,
            )?),
        }),
        "app" => {
            let func = decode_expr(
                v.get("fn")
                    .ok_or_else(|| AstError::new("missing 'fn' in app"))?,
            )?;
            let mut args = Vec::new();
            for a in req_array(v, "args")? {
                args.push(decode_expr(a)?);
            }
            Ok(Expr::App {
                func: Box::new(func),
                args,
            })
        }
        "ternary" => Ok(Expr::Ternary {
            cond: Box::new(decode_expr(
                v.get("cond")
                    .ok_or_else(|| AstError::new("missing 'cond' in ternary"))?,
            )?),
            then_br: Box::new(decode_expr(
                v.get("then")
                    .ok_or_else(|| AstError::new("missing 'then' in ternary"))?,
            )?),
            else_br: Box::new(decode_expr(
                v.get("else")
                    .ok_or_else(|| AstError::new("missing 'else' in ternary"))?,
            )?),
        }),
        "case" => {
            let scrutinee = decode_expr(
                v.get("scrutinee")
                    .ok_or_else(|| AstError::new("missing 'scrutinee' in case"))?,
            )?;
            let mut alts = Vec::new();
            for a in req_array(v, "alts")? {
                let pat = decode_pat(
                    a.get("pat")
                        .ok_or_else(|| AstError::new("missing 'pat' in case alt"))?,
                )?;
                let rhs = decode_rhs(
                    a.get("rhs")
                        .ok_or_else(|| AstError::new("missing 'rhs' in case alt"))?,
                )?;
                let mut wheres = Vec::new();
                for w in opt_array(a, "wheres")? {
                    wheres.push(decode_binding(w)?);
                }
                alts.push(Alt { pat, rhs, wheres });
            }
            Ok(Expr::Case {
                scrutinee: Box::new(scrutinee),
                alts,
            })
        }
        "list" => {
            let mut elems = Vec::new();
            for e in req_array(v, "elems")? {
                elems.push(decode_expr(e)?);
            }
            Ok(Expr::List(elems))
        }
        "tuple" => {
            let mut elems = Vec::new();
            for e in req_array(v, "elems")? {
                elems.push(decode_expr(e)?);
            }
            Ok(Expr::Tuple(elems))
        }
        "rec" => {
            let module = opt_str(v, "mod")?;
            let name = req_str(v, "name")?.to_owned();
            let mut fields = Vec::new();
            for f in req_array(v, "fields")? {
                let k = req_str(f, "name")?.to_owned();
                let e = decode_expr(
                    f.get("expr")
                        .ok_or_else(|| AstError::new("missing 'expr' in rec field"))?,
                )?;
                fields.push((k, e));
            }
            Ok(Expr::Rec {
                module,
                name,
                fields,
            })
        }
        "perform" => {
            let eff = opt_str(v, "eff")?;
            let op = req_str(v, "op")?.to_owned();
            let mut args = Vec::new();
            for a in opt_array(v, "args")? {
                args.push(decode_expr(a)?);
            }
            Ok(Expr::Perform { eff, op, args })
        }
        "handle" => {
            let body = decode_expr(
                v.get("body")
                    .ok_or_else(|| AstError::new("missing 'body' in handle"))?,
            )?;
            let mut handlers = Vec::new();
            for h in req_array(v, "handlers")? {
                let op = req_str(h, "op")?.to_owned();
                let mut pats = Vec::new();
                for p in opt_array(h, "pats")? {
                    pats.push(decode_pat(p)?);
                }
                let hbody = decode_expr(
                    h.get("body")
                        .ok_or_else(|| AstError::new("missing 'body' in handler"))?,
                )?;
                handlers.push(HandlerClause {
                    op,
                    pats,
                    body: hbody,
                });
            }
            let ret = match v.get("ret") {
                None | Some(JsonValue::Null) => None,
                Some(r) => Some(Box::new(ReturnClause {
                    pat: decode_pat(
                        r.get("pat")
                            .ok_or_else(|| AstError::new("missing 'pat' in return clause"))?,
                    )?,
                    body: decode_expr(
                        r.get("body")
                            .ok_or_else(|| AstError::new("missing 'body' in return clause"))?,
                    )?,
                })),
            };
            Ok(Expr::Handle {
                body: Box::new(body),
                handlers,
                ret,
            })
        }
        "resume" => Ok(Expr::Resume(Box::new(decode_expr(
            v.get("arg")
                .ok_or_else(|| AstError::new("missing 'arg' in resume"))?,
        )?))),
        "assume" => Ok(Expr::Assume {
            pred: Box::new(decode_expr(
                v.get("pred")
                    .ok_or_else(|| AstError::new("missing 'pred' in assume"))?,
            )?),
            body: Box::new(decode_expr(
                v.get("body")
                    .ok_or_else(|| AstError::new("missing 'body' in assume"))?,
            )?),
        }),
        other => Err(AstError::new(format!("unknown expr kind '{other}'"))),
    }
}
