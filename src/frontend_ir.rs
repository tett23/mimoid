use crate::builtins::{
    BuiltinFnInfo, BuiltinKind, CtorInfo, ValType, default_builtins, default_ctors,
};
use crate::json::{JsonValue, parse_json};
use crate::mcore::{
    ConstraintPred, CoreAlt, CoreExpr, CoreFunc, CoreHandler, CoreProgram, CycleMode, HandlerKind,
    LowerError, PrimOp, Purity, infer_expr_purity,
};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

pub const MCORE_IR_SCHEMA_VERSION: u32 = 1;

pub type FrontendValType = ValType;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendCtor {
    pub name: String,
    pub tag: u32,
    pub arity: usize,
    pub field_names: Vec<String>,
    pub field_types: Vec<FrontendValType>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontendBuiltin {
    pub name: String,
    pub arity: usize,
    pub kind: BuiltinKind,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendCoreModule {
    pub schema_version: u32,
    pub source_lang: Option<String>,
    pub ctors: Vec<FrontendCtor>,
    pub builtins: Vec<FrontendBuiltin>,
    pub funcs: Vec<FrontendFunc>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendFunc {
    pub name: String,
    pub is_pub: bool,
    pub params: Vec<String>,
    pub param_types: Vec<FrontendValType>,
    pub ret_type: FrontendValType,
    pub constraints: Vec<String>,
    pub erased_params: BTreeSet<usize>,
    pub assumes: Vec<ConstraintPred>,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendAlt {
    pub tag: u32,
    pub ctor_name: String,
    pub bindings: Vec<String>,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FrontendHandler {
    pub op: String,
    pub params: Vec<String>,
    pub kind: HandlerKind,
    pub body: FrontendExpr,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FrontendExpr {
    Var(String),
    IntLit(i64),
    BoolLit(bool),
    StrLit(String),
    UnitLit,
    Erased,
    Let {
        name: String,
        value: Box<FrontendExpr>,
        body: Box<FrontendExpr>,
        purity: Option<Purity>,
    },
    LetThunk {
        name: String,
        cycle_mode: CycleMode,
        value: Box<FrontendExpr>,
        body: Box<FrontendExpr>,
    },
    Force(Box<FrontendExpr>),
    Join {
        name: String,
        params: Vec<String>,
        body: Box<FrontendExpr>,
        cont: Box<FrontendExpr>,
    },
    Jump {
        name: String,
        args: Vec<FrontendExpr>,
    },
    Prim {
        op: PrimOp,
        args: Vec<FrontendExpr>,
    },
    MakeCon {
        tag: u32,
        ctor_name: String,
        fields: Vec<FrontendExpr>,
    },
    Case {
        scrutinee: Box<FrontendExpr>,
        alts: Vec<FrontendAlt>,
        default: Option<Box<FrontendExpr>>,
    },
    If {
        cond: Box<FrontendExpr>,
        then_br: Box<FrontendExpr>,
        else_br: Box<FrontendExpr>,
    },
    App {
        func: String,
        args: Vec<FrontendExpr>,
        is_tail: bool,
    },
    BuiltinCall {
        name: String,
        args: Vec<FrontendExpr>,
    },
    Closure {
        func: String,
        captures: Vec<FrontendExpr>,
    },
    CallClosure {
        closure: Box<FrontendExpr>,
        args: Vec<FrontendExpr>,
        is_tail: bool,
    },
    Perform {
        eff: Option<String>,
        op: String,
        args: Vec<FrontendExpr>,
    },
    Handle {
        body: Box<FrontendExpr>,
        handlers: Vec<FrontendHandler>,
        ret: Option<(String, Box<FrontendExpr>)>,
    },
    Resume(Box<FrontendExpr>),
    Assume {
        pred: ConstraintPred,
        body: Box<FrontendExpr>,
    },
}

pub fn core_expr_to_frontend(expr: &CoreExpr) -> FrontendExpr {
    match expr {
        CoreExpr::Var(v) => FrontendExpr::Var(v.clone()),
        CoreExpr::IntLit(n) => FrontendExpr::IntLit(*n),
        CoreExpr::BoolLit(b) => FrontendExpr::BoolLit(*b),
        CoreExpr::StrLit(s) => FrontendExpr::StrLit(s.clone()),
        CoreExpr::UnitLit => FrontendExpr::UnitLit,
        CoreExpr::Erased => FrontendExpr::Erased,
        CoreExpr::Let {
            name,
            value,
            body,
            purity,
        } => FrontendExpr::Let {
            name: name.clone(),
            value: Box::new(core_expr_to_frontend(value)),
            body: Box::new(core_expr_to_frontend(body)),
            purity: Some(*purity),
        },
        CoreExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => FrontendExpr::LetThunk {
            name: name.clone(),
            cycle_mode: *cycle_mode,
            value: Box::new(core_expr_to_frontend(value)),
            body: Box::new(core_expr_to_frontend(body)),
        },
        CoreExpr::Force(e) => FrontendExpr::Force(Box::new(core_expr_to_frontend(e))),
        CoreExpr::Join {
            name,
            params,
            body,
            cont,
        } => FrontendExpr::Join {
            name: name.clone(),
            params: params.clone(),
            body: Box::new(core_expr_to_frontend(body)),
            cont: Box::new(core_expr_to_frontend(cont)),
        },
        CoreExpr::Jump { name, args } => FrontendExpr::Jump {
            name: name.clone(),
            args: args.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::Prim { op, args } => FrontendExpr::Prim {
            op: *op,
            args: args.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => FrontendExpr::MakeCon {
            tag: *tag,
            ctor_name: ctor_name.clone(),
            fields: fields.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::Case {
            scrutinee,
            alts,
            default,
        } => FrontendExpr::Case {
            scrutinee: Box::new(core_expr_to_frontend(scrutinee)),
            alts: alts
                .iter()
                .map(|a| FrontendAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name.clone(),
                    bindings: a.bindings.clone(),
                    body: core_expr_to_frontend(&a.body),
                })
                .collect(),
            default: default.as_ref().map(|d| Box::new(core_expr_to_frontend(d))),
        },
        CoreExpr::If {
            cond,
            then_br,
            else_br,
        } => FrontendExpr::If {
            cond: Box::new(core_expr_to_frontend(cond)),
            then_br: Box::new(core_expr_to_frontend(then_br)),
            else_br: Box::new(core_expr_to_frontend(else_br)),
        },
        CoreExpr::App {
            func,
            args,
            is_tail,
        } => FrontendExpr::App {
            func: func.clone(),
            args: args.iter().map(core_expr_to_frontend).collect(),
            is_tail: *is_tail,
        },
        CoreExpr::BuiltinCall { name, args } => FrontendExpr::BuiltinCall {
            name: name.clone(),
            args: args.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::Closure { func, captures } => FrontendExpr::Closure {
            func: func.clone(),
            captures: captures.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => FrontendExpr::CallClosure {
            closure: Box::new(core_expr_to_frontend(closure)),
            args: args.iter().map(core_expr_to_frontend).collect(),
            is_tail: *is_tail,
        },
        CoreExpr::Perform { eff, op, args } => FrontendExpr::Perform {
            eff: eff.clone(),
            op: op.clone(),
            args: args.iter().map(core_expr_to_frontend).collect(),
        },
        CoreExpr::Handle {
            body,
            handlers,
            ret,
        } => FrontendExpr::Handle {
            body: Box::new(core_expr_to_frontend(body)),
            handlers: handlers
                .iter()
                .map(|h| FrontendHandler {
                    op: h.op.clone(),
                    params: h.params.clone(),
                    kind: h.kind,
                    body: core_expr_to_frontend(&h.body),
                })
                .collect(),
            ret: ret
                .as_ref()
                .map(|(v, b)| (v.clone(), Box::new(core_expr_to_frontend(b)))),
        },
        CoreExpr::Resume(e) => FrontendExpr::Resume(Box::new(core_expr_to_frontend(e))),
        CoreExpr::Assume { pred, body } => FrontendExpr::Assume {
            pred: pred.clone(),
            body: Box::new(core_expr_to_frontend(body)),
        },
    }
}

pub fn core_func_to_frontend(func: &CoreFunc) -> FrontendFunc {
    FrontendFunc {
        name: func.name.clone(),
        is_pub: func.is_pub,
        params: func.params.clone(),
        param_types: func.param_types.clone(),
        ret_type: func.ret_type,
        constraints: func.constraints.clone(),
        erased_params: func.erased_params.clone(),
        assumes: func.assumes.clone(),
        body: core_expr_to_frontend(&func.body),
    }
}

pub fn lower_frontend_core(module: &FrontendCoreModule) -> Result<CoreProgram, LowerError> {
    if module.schema_version != MCORE_IR_SCHEMA_VERSION {
        return Err(LowerError::new(format!(
            "unsupported mcore-ir schema_version {} (expected {})",
            module.schema_version, MCORE_IR_SCHEMA_VERSION
        )));
    }

    let mut ctors = default_ctors();
    for c in &module.ctors {
        if c.arity != c.field_names.len() {
            return Err(LowerError::new(format!(
                "ctor '{}' arity {} does not match field_names length {}",
                c.name,
                c.arity,
                c.field_names.len()
            )));
        }
        if c.field_types.len() != c.arity {
            return Err(LowerError::new(format!(
                "ctor '{}' arity {} does not match field_types length {}",
                c.name,
                c.arity,
                c.field_types.len()
            )));
        }
        ctors.insert(
            c.name.clone(),
            CtorInfo {
                tag: c.tag,
                arity: c.arity,
                field_names: c.field_names.clone(),
                field_types: c.field_types.clone(),
            },
        );
    }

    let mut builtins = default_builtins();
    for b in &module.builtins {
        builtins.insert(
            b.name.clone(),
            BuiltinFnInfo {
                arity: b.arity,
                kind: b.kind,
            },
        );
    }

    let mut funcs = Vec::with_capacity(module.funcs.len());
    for f in &module.funcs {
        if f.param_types.len() != f.params.len() {
            return Err(LowerError::new(format!(
                "func '{}' params length {} does not match param_types length {}",
                f.name,
                f.params.len(),
                f.param_types.len()
            )));
        }
        for &idx in &f.erased_params {
            if idx >= f.params.len() {
                return Err(LowerError::new(format!(
                    "func '{}' erased_params index {} out of bounds for {} params",
                    f.name,
                    idx,
                    f.params.len()
                )));
            }
        }
        let body = lower_frontend_expr(&f.body, &builtins)?;
        let purity = infer_expr_purity(&body);
        funcs.push(CoreFunc {
            name: f.name.clone(),
            is_pub: f.is_pub,
            params: f.params.clone(),
            param_types: f.param_types.clone(),
            ret_type: f.ret_type,
            erased_params: f.erased_params.clone(),
            constraints: f.constraints.clone(),
            assumes: f.assumes.clone(),
            purity,
            body,
        });
    }

    Ok(CoreProgram { funcs, ctors })
}

fn lower_frontend_expr(
    expr: &FrontendExpr,
    builtins: &BTreeMap<String, BuiltinFnInfo>,
) -> Result<CoreExpr, LowerError> {
    match expr {
        FrontendExpr::Var(v) => Ok(CoreExpr::Var(v.clone())),
        FrontendExpr::IntLit(n) => Ok(CoreExpr::IntLit(*n)),
        FrontendExpr::BoolLit(b) => Ok(CoreExpr::BoolLit(*b)),
        FrontendExpr::StrLit(s) => Ok(CoreExpr::StrLit(s.clone())),
        FrontendExpr::UnitLit => Ok(CoreExpr::UnitLit),
        FrontendExpr::Erased => Ok(CoreExpr::Erased),
        FrontendExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            let v = lower_frontend_expr(value, builtins)?;
            let b = lower_frontend_expr(body, builtins)?;
            let p = purity.unwrap_or_else(|| infer_expr_purity(&v));
            Ok(CoreExpr::Let {
                name: name.clone(),
                value: Box::new(v),
                body: Box::new(b),
                purity: p,
            })
        }
        FrontendExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => Ok(CoreExpr::LetThunk {
            name: name.clone(),
            cycle_mode: *cycle_mode,
            value: Box::new(lower_frontend_expr(value, builtins)?),
            body: Box::new(lower_frontend_expr(body, builtins)?),
        }),
        FrontendExpr::Force(e) => Ok(CoreExpr::Force(Box::new(lower_frontend_expr(e, builtins)?))),
        FrontendExpr::Join {
            name,
            params,
            body,
            cont,
        } => Ok(CoreExpr::Join {
            name: name.clone(),
            params: params.clone(),
            body: Box::new(lower_frontend_expr(body, builtins)?),
            cont: Box::new(lower_frontend_expr(cont, builtins)?),
        }),
        FrontendExpr::Jump { name, args } => Ok(CoreExpr::Jump {
            name: name.clone(),
            args: lower_frontend_exprs(args, builtins)?,
        }),
        FrontendExpr::Prim { op, args } => Ok(CoreExpr::Prim {
            op: *op,
            args: lower_frontend_exprs(args, builtins)?,
        }),
        FrontendExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => Ok(CoreExpr::MakeCon {
            tag: *tag,
            ctor_name: ctor_name.clone(),
            fields: lower_frontend_exprs(fields, builtins)?,
        }),
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            let mut out_alts = Vec::with_capacity(alts.len());
            for a in alts {
                out_alts.push(CoreAlt {
                    tag: a.tag,
                    ctor_name: a.ctor_name.clone(),
                    bindings: a.bindings.clone(),
                    body: lower_frontend_expr(&a.body, builtins)?,
                });
            }
            let out_def = match default {
                Some(d) => Some(Box::new(lower_frontend_expr(d, builtins)?)),
                None => None,
            };
            Ok(CoreExpr::Case {
                scrutinee: Box::new(lower_frontend_expr(scrutinee, builtins)?),
                alts: out_alts,
                default: out_def,
            })
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => Ok(CoreExpr::If {
            cond: Box::new(lower_frontend_expr(cond, builtins)?),
            then_br: Box::new(lower_frontend_expr(then_br, builtins)?),
            else_br: Box::new(lower_frontend_expr(else_br, builtins)?),
        }),
        FrontendExpr::App {
            func,
            args,
            is_tail,
        } => Ok(CoreExpr::App {
            func: func.clone(),
            args: lower_frontend_exprs(args, builtins)?,
            is_tail: *is_tail,
        }),
        FrontendExpr::BuiltinCall { name, args } => {
            let lowered_args = lower_frontend_exprs(args, builtins)?;
            if let Some(binfo) = builtins.get(name) {
                if binfo.arity != lowered_args.len() {
                    return Err(LowerError::new(format!(
                        "builtin '{}' expects {} args, got {}",
                        name,
                        binfo.arity,
                        lowered_args.len()
                    )));
                }
                if binfo.kind == BuiltinKind::Div && lowered_args.len() == 2 {
                    return Ok(CoreExpr::Prim {
                        op: PrimOp::Div,
                        args: lowered_args,
                    });
                }
            }
            Ok(CoreExpr::BuiltinCall {
                name: name.clone(),
                args: lowered_args,
            })
        }
        FrontendExpr::Closure { func, captures } => Ok(CoreExpr::Closure {
            func: func.clone(),
            captures: lower_frontend_exprs(captures, builtins)?,
        }),
        FrontendExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => Ok(CoreExpr::CallClosure {
            closure: Box::new(lower_frontend_expr(closure, builtins)?),
            args: lower_frontend_exprs(args, builtins)?,
            is_tail: *is_tail,
        }),
        FrontendExpr::Perform { eff, op, args } => Ok(CoreExpr::Perform {
            eff: eff.clone(),
            op: op.clone(),
            args: lower_frontend_exprs(args, builtins)?,
        }),
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            let mut out_handlers = Vec::with_capacity(handlers.len());
            for h in handlers {
                out_handlers.push(CoreHandler {
                    op: h.op.clone(),
                    params: h.params.clone(),
                    kind: h.kind,
                    body: lower_frontend_expr(&h.body, builtins)?,
                });
            }
            let out_ret = match ret {
                Some((v, b)) => Some((v.clone(), Box::new(lower_frontend_expr(b, builtins)?))),
                None => None,
            };
            Ok(CoreExpr::Handle {
                body: Box::new(lower_frontend_expr(body, builtins)?),
                handlers: out_handlers,
                ret: out_ret,
            })
        }
        FrontendExpr::Resume(e) => Ok(CoreExpr::Resume(Box::new(lower_frontend_expr(
            e, builtins,
        )?))),
        FrontendExpr::Assume { pred, body } => Ok(CoreExpr::Assume {
            pred: pred.clone(),
            body: Box::new(lower_frontend_expr(body, builtins)?),
        }),
    }
}

fn lower_frontend_exprs(
    exprs: &[FrontendExpr],
    builtins: &BTreeMap<String, BuiltinFnInfo>,
) -> Result<Vec<CoreExpr>, LowerError> {
    let mut out = Vec::with_capacity(exprs.len());
    for e in exprs {
        out.push(lower_frontend_expr(e, builtins)?);
    }
    Ok(out)
}

pub fn parse_frontend_core_json(input: &str) -> Result<FrontendCoreModule, String> {
    let root = parse_json(input).map_err(|e| e.to_string())?;
    if !matches!(root, JsonValue::Object(_)) {
        return Err("expected top-level JSON object for mcore-ir".to_owned());
    }
    let schema_version = req_u32(&root, "schema_version")?;
    if schema_version != MCORE_IR_SCHEMA_VERSION {
        return Err(format!(
            "unsupported mcore-ir schema_version {schema_version} (expected {MCORE_IR_SCHEMA_VERSION})"
        ));
    }
    let source_lang = opt_str(&root, "source_lang")?;

    let mut ctors = Vec::new();
    for item in opt_array(&root, "ctors")? {
        ctors.push(decode_ctor(item)?);
    }

    let mut builtins = Vec::new();
    for item in opt_array(&root, "builtins")? {
        builtins.push(decode_builtin(item)?);
    }

    let mut funcs = Vec::new();
    for item in opt_array(&root, "funcs")? {
        funcs.push(decode_func(item)?);
    }

    Ok(FrontendCoreModule {
        schema_version,
        source_lang,
        ctors,
        builtins,
        funcs,
    })
}

impl FrontendCoreModule {
    #[must_use]
    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        out.push('{');
        out.push_str("\"schema_version\":");
        let _ = write!(out, "{}", self.schema_version);
        out.push_str(",\"source_lang\":");
        match &self.source_lang {
            Some(lang) => push_json_str(&mut out, lang),
            None => out.push_str("null"),
        }
        out.push_str(",\"ctors\":[");
        for (i, c) in self.ctors.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_ctor_json(&mut out, c);
        }
        out.push_str("],\"builtins\":[");
        for (i, b) in self.builtins.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_builtin_json(&mut out, b);
        }
        out.push_str("],\"funcs\":[");
        for (i, f) in self.funcs.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            write_func_json(&mut out, f);
        }
        out.push_str("]}");
        out
    }
}

fn decode_ctor(v: &JsonValue) -> Result<FrontendCtor, String> {
    let name = req_str(v, "name")?.to_owned();
    let tag = req_u32(v, "tag")?;
    let arity = req_usize(v, "arity")?;
    let field_names = req_str_array(v, "field_names")?;
    let field_types = match v.get("field_types") {
        Some(JsonValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(decode_val_type(item)?);
            }
            out
        }
        Some(_) => return Err("field 'field_types' must be an array".to_owned()),
        None => return Err("missing field 'field_types'".to_owned()),
    };
    if arity != field_names.len() {
        return Err(format!(
            "ctor '{name}' arity {arity} does not match field_names length {}",
            field_names.len()
        ));
    }
    if field_types.len() != arity {
        return Err(format!(
            "ctor '{name}' arity {arity} does not match field_types length {}",
            field_types.len()
        ));
    }
    Ok(FrontendCtor {
        name,
        tag,
        arity,
        field_names,
        field_types,
    })
}

fn decode_builtin(v: &JsonValue) -> Result<FrontendBuiltin, String> {
    let name = req_str(v, "name")?.to_owned();
    let arity = req_usize(v, "arity")?;
    let kind = match req_str(v, "kind")? {
        "div" => BuiltinKind::Div,
        "stub" => BuiltinKind::Stub,
        other => return Err(format!("invalid BuiltinKind '{other}'")),
    };
    Ok(FrontendBuiltin { name, arity, kind })
}

fn decode_func(v: &JsonValue) -> Result<FrontendFunc, String> {
    let name = req_str(v, "name")?.to_owned();
    let is_pub = req_bool(v, "is_pub")?;
    let params = req_str_array(v, "params")?;
    let param_types = match v.get("param_types") {
        Some(JsonValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(decode_val_type(item)?);
            }
            out
        }
        Some(_) => return Err("field 'param_types' must be an array".to_owned()),
        None => return Err("missing field 'param_types'".to_owned()),
    };
    if param_types.len() != params.len() {
        return Err(format!(
            "func '{name}' params length {} does not match param_types length {}",
            params.len(),
            param_types.len()
        ));
    }
    let ret_type = match v.get("ret_type") {
        Some(val) => decode_val_type(val)?,
        None => return Err("missing field 'ret_type'".to_owned()),
    };
    let constraints = match v.get("constraints") {
        Some(JsonValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(
                    item.as_str()
                        .ok_or_else(|| "expected string in 'constraints'".to_owned())?
                        .to_owned(),
                );
            }
            out
        }
        Some(_) => return Err("field 'constraints' must be an array".to_owned()),
        None => Vec::new(),
    };
    let erased_params = match v.get("erased_params") {
        Some(JsonValue::Array(items)) => {
            let mut set = BTreeSet::new();
            for item in items {
                let idx = json_to_usize(item)?;
                if idx >= params.len() {
                    return Err(format!(
                        "func '{name}' erased_params index {idx} out of bounds"
                    ));
                }
                set.insert(idx);
            }
            set
        }
        Some(_) => return Err("field 'erased_params' must be an array".to_owned()),
        None => BTreeSet::new(),
    };
    let assumes = match v.get("assumes") {
        Some(JsonValue::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(decode_constraint_pred(item)?);
            }
            out
        }
        Some(_) => return Err("field 'assumes' must be an array".to_owned()),
        None => Vec::new(),
    };
    let body_val = v
        .get("body")
        .ok_or_else(|| "missing field 'body'".to_owned())?;
    let body = decode_expr(body_val)?;
    Ok(FrontendFunc {
        name,
        is_pub,
        params,
        param_types,
        ret_type,
        constraints,
        erased_params,
        assumes,
        body,
    })
}

fn decode_expr(v: &JsonValue) -> Result<FrontendExpr, String> {
    let kind = req_str(v, "kind")?;
    match kind {
        "var" => Ok(FrontendExpr::Var(req_str(v, "name")?.to_owned())),
        "int" => Ok(FrontendExpr::IntLit(req_i64(v, "value")?)),
        "bool" => Ok(FrontendExpr::BoolLit(req_bool(v, "value")?)),
        "str" => Ok(FrontendExpr::StrLit(req_str(v, "value")?.to_owned())),
        "unit" => Ok(FrontendExpr::UnitLit),
        "erased" => Ok(FrontendExpr::Erased),
        "let" => {
            let name = req_str(v, "name")?.to_owned();
            let value = decode_expr(req_val(v, "value")?)?;
            let body = decode_expr(req_val(v, "body")?)?;
            let purity = match v.get("purity") {
                None | Some(JsonValue::Null) => None,
                Some(p) => Some(decode_purity(p)?),
            };
            Ok(FrontendExpr::Let {
                name,
                value: Box::new(value),
                body: Box::new(body),
                purity,
            })
        }
        "let_thunk" => Ok(FrontendExpr::LetThunk {
            name: req_str(v, "name")?.to_owned(),
            cycle_mode: decode_cycle_mode(req_val(v, "cycle_mode")?)?,
            value: Box::new(decode_expr(req_val(v, "value")?)?),
            body: Box::new(decode_expr(req_val(v, "body")?)?),
        }),
        "force" => Ok(FrontendExpr::Force(Box::new(decode_expr(req_val(
            v, "expr",
        )?)?))),
        "join" => Ok(FrontendExpr::Join {
            name: req_str(v, "name")?.to_owned(),
            params: req_str_array(v, "params")?,
            body: Box::new(decode_expr(req_val(v, "body")?)?),
            cont: Box::new(decode_expr(req_val(v, "cont")?)?),
        }),
        "jump" => Ok(FrontendExpr::Jump {
            name: req_str(v, "name")?.to_owned(),
            args: decode_expr_array(v, "args")?,
        }),
        "prim" => Ok(FrontendExpr::Prim {
            op: decode_prim_op(req_val(v, "op")?)?,
            args: decode_expr_array(v, "args")?,
        }),
        "make_con" => Ok(FrontendExpr::MakeCon {
            tag: req_u32(v, "tag")?,
            ctor_name: req_str(v, "ctor_name")?.to_owned(),
            fields: decode_expr_array(v, "fields")?,
        }),
        "case" => {
            let scrutinee = Box::new(decode_expr(req_val(v, "scrutinee")?)?);
            let alts_arr = req_array(v, "alts")?;
            let mut alts = Vec::with_capacity(alts_arr.len());
            for a in alts_arr {
                alts.push(decode_alt(a)?);
            }
            let default = match v.get("default") {
                None | Some(JsonValue::Null) => None,
                Some(d) => Some(Box::new(decode_expr(d)?)),
            };
            Ok(FrontendExpr::Case {
                scrutinee,
                alts,
                default,
            })
        }
        "if" => Ok(FrontendExpr::If {
            cond: Box::new(decode_expr(req_val(v, "cond")?)?),
            then_br: Box::new(decode_expr(req_val(v, "then")?)?),
            else_br: Box::new(decode_expr(req_val(v, "else")?)?),
        }),
        "app" => Ok(FrontendExpr::App {
            func: req_str(v, "func")?.to_owned(),
            args: decode_expr_array(v, "args")?,
            is_tail: req_bool(v, "is_tail")?,
        }),
        "builtin_call" => Ok(FrontendExpr::BuiltinCall {
            name: req_str(v, "name")?.to_owned(),
            args: decode_expr_array(v, "args")?,
        }),
        "closure" => Ok(FrontendExpr::Closure {
            func: req_str(v, "func")?.to_owned(),
            captures: decode_expr_array(v, "captures")?,
        }),
        "call_closure" => Ok(FrontendExpr::CallClosure {
            closure: Box::new(decode_expr(req_val(v, "closure")?)?),
            args: decode_expr_array(v, "args")?,
            is_tail: req_bool(v, "is_tail")?,
        }),
        "perform" => Ok(FrontendExpr::Perform {
            eff: opt_str(v, "eff")?,
            op: req_str(v, "op")?.to_owned(),
            args: decode_expr_array(v, "args")?,
        }),
        "handle" => {
            let body = Box::new(decode_expr(req_val(v, "body")?)?);
            let handlers_arr = req_array(v, "handlers")?;
            let mut handlers = Vec::with_capacity(handlers_arr.len());
            for h in handlers_arr {
                handlers.push(decode_handler(h)?);
            }
            let ret = match v.get("ret") {
                None | Some(JsonValue::Null) => None,
                Some(r) => {
                    let var = req_str(r, "var")?.to_owned();
                    let rbody = Box::new(decode_expr(req_val(r, "body")?)?);
                    Some((var, rbody))
                }
            };
            Ok(FrontendExpr::Handle {
                body,
                handlers,
                ret,
            })
        }
        "resume" => Ok(FrontendExpr::Resume(Box::new(decode_expr(req_val(
            v, "expr",
        )?)?))),
        "assume" => Ok(FrontendExpr::Assume {
            pred: decode_constraint_pred(req_val(v, "pred")?)?,
            body: Box::new(decode_expr(req_val(v, "body")?)?),
        }),
        other => Err(format!("unknown FrontendExpr kind '{other}'")),
    }
}

fn decode_alt(v: &JsonValue) -> Result<FrontendAlt, String> {
    Ok(FrontendAlt {
        tag: req_u32(v, "tag")?,
        ctor_name: req_str(v, "ctor_name")?.to_owned(),
        bindings: req_str_array(v, "bindings")?,
        body: decode_expr(req_val(v, "body")?)?,
    })
}

fn decode_handler(v: &JsonValue) -> Result<FrontendHandler, String> {
    Ok(FrontendHandler {
        op: req_str(v, "op")?.to_owned(),
        params: req_str_array(v, "params")?,
        kind: decode_handler_kind(req_val(v, "kind")?)?,
        body: decode_expr(req_val(v, "body")?)?,
    })
}

fn decode_expr_array(v: &JsonValue, key: &str) -> Result<Vec<FrontendExpr>, String> {
    let arr = req_array(v, key)?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(decode_expr(item)?);
    }
    Ok(out)
}

fn decode_val_type(v: &JsonValue) -> Result<ValType, String> {
    let s = v
        .as_str()
        .ok_or_else(|| "expected string for ValType".to_owned())?;
    match s {
        "scalar" => Ok(ValType::Scalar),
        "heap_ptr" => Ok(ValType::HeapPtr),
        "small_int" => Ok(ValType::SmallInt),
        "unknown" => Ok(ValType::Unknown),
        other => Err(format!("invalid ValType '{other}'")),
    }
}

fn decode_prim_op(v: &JsonValue) -> Result<PrimOp, String> {
    let s = v
        .as_str()
        .ok_or_else(|| "expected string for PrimOp".to_owned())?;
    match s {
        "add" => Ok(PrimOp::Add),
        "sub" => Ok(PrimOp::Sub),
        "mul" => Ok(PrimOp::Mul),
        "div" => Ok(PrimOp::Div),
        "mod" => Ok(PrimOp::Mod),
        "neg" => Ok(PrimOp::Neg),
        "eq" => Ok(PrimOp::Eq),
        "ne" => Ok(PrimOp::Ne),
        "lt" => Ok(PrimOp::Lt),
        "le" => Ok(PrimOp::Le),
        "gt" => Ok(PrimOp::Gt),
        "ge" => Ok(PrimOp::Ge),
        "append" => Ok(PrimOp::Append),
        "str_eq" => Ok(PrimOp::StrEq),
        other => Err(format!("invalid PrimOp '{other}'")),
    }
}

fn decode_constraint_pred(v: &JsonValue) -> Result<ConstraintPred, String> {
    let kind = req_str(v, "kind")?;
    let var = req_str(v, "var")?.to_owned();
    match kind {
        "gt_zero" => Ok(ConstraintPred::GtZero(var)),
        "ge_zero" => Ok(ConstraintPred::GeZero(var)),
        "ne_zero" => Ok(ConstraintPred::NeZero(var)),
        other => Err(format!("invalid ConstraintPred kind '{other}'")),
    }
}

fn decode_handler_kind(v: &JsonValue) -> Result<HandlerKind, String> {
    let s = v
        .as_str()
        .ok_or_else(|| "expected string for HandlerKind".to_owned())?;
    match s {
        "tail_resumptive" => Ok(HandlerKind::TailResumptive),
        "abortive" => Ok(HandlerKind::Abortive),
        "general_cont" => Ok(HandlerKind::GeneralCont),
        other => Err(format!("invalid HandlerKind '{other}'")),
    }
}

fn decode_cycle_mode(v: &JsonValue) -> Result<CycleMode, String> {
    let s = v
        .as_str()
        .ok_or_else(|| "expected string for CycleMode".to_owned())?;
    match s {
        "strict_cycle_error" => Ok(CycleMode::StrictCycleError),
        "blackhole" => Ok(CycleMode::Blackhole),
        other => Err(format!("invalid CycleMode '{other}'")),
    }
}

fn decode_purity(v: &JsonValue) -> Result<Purity, String> {
    let s = v
        .as_str()
        .ok_or_else(|| "expected string for Purity".to_owned())?;
    match s {
        "total_pure" => Ok(Purity::TotalPure),
        "partial_pure" => Ok(Purity::PartialPure),
        "read_only_effect" => Ok(Purity::ReadOnlyEffect),
        "mut_or_host_effect" => Ok(Purity::MutOrHostEffect),
        other => Err(format!("invalid Purity '{other}'")),
    }
}

fn req_val<'a>(v: &'a JsonValue, key: &str) -> Result<&'a JsonValue, String> {
    v.get(key)
        .ok_or_else(|| format!("missing required field '{key}'"))
}

fn req_str<'a>(v: &'a JsonValue, key: &str) -> Result<&'a str, String> {
    req_val(v, key)?
        .as_str()
        .ok_or_else(|| format!("field '{key}' must be a string"))
}

fn opt_str(v: &JsonValue, key: &str) -> Result<Option<String>, String> {
    match v.get(key) {
        None | Some(JsonValue::Null) => Ok(None),
        Some(JsonValue::Str(s)) => Ok(Some(s.clone())),
        Some(_) => Err(format!("field '{key}' must be a string or null")),
    }
}

fn req_bool(v: &JsonValue, key: &str) -> Result<bool, String> {
    req_val(v, key)?
        .as_bool()
        .ok_or_else(|| format!("field '{key}' must be a boolean"))
}

fn req_u32(v: &JsonValue, key: &str) -> Result<u32, String> {
    match req_val(v, key)? {
        JsonValue::Num(n) => n
            .parse::<u32>()
            .map_err(|_| format!("field '{key}' must be an unsigned 32-bit integer, got '{n}'")),
        _ => Err(format!("field '{key}' must be an integer")),
    }
}

fn req_i64(v: &JsonValue, key: &str) -> Result<i64, String> {
    match req_val(v, key)? {
        JsonValue::Num(n) => n
            .parse::<i64>()
            .map_err(|_| format!("field '{key}' must be a 64-bit integer, got '{n}'")),
        _ => Err(format!("field '{key}' must be an integer")),
    }
}

fn json_to_usize(v: &JsonValue) -> Result<usize, String> {
    match v {
        JsonValue::Num(n) => n
            .parse::<usize>()
            .map_err(|_| format!("expected non-negative integer, got '{n}'")),
        _ => Err("expected non-negative integer".to_owned()),
    }
}

fn req_usize(v: &JsonValue, key: &str) -> Result<usize, String> {
    match req_val(v, key)? {
        JsonValue::Num(n) => n
            .parse::<usize>()
            .map_err(|_| format!("field '{key}' must be a non-negative integer, got '{n}'")),
        _ => Err(format!("field '{key}' must be an integer")),
    }
}

fn req_array<'a>(v: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], String> {
    req_val(v, key)?
        .as_array()
        .ok_or_else(|| format!("field '{key}' must be an array"))
}

fn opt_array<'a>(v: &'a JsonValue, key: &str) -> Result<&'a [JsonValue], String> {
    match v.get(key) {
        None | Some(JsonValue::Null) => Ok(&[]),
        Some(JsonValue::Array(arr)) => Ok(arr.as_slice()),
        Some(_) => Err(format!("field '{key}' must be an array")),
    }
}

fn req_str_array(v: &JsonValue, key: &str) -> Result<Vec<String>, String> {
    let arr = req_array(v, key)?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(
            item.as_str()
                .ok_or_else(|| format!("expected string in array '{key}'"))?
                .to_owned(),
        );
    }
    Ok(out)
}

fn push_json_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_str_array(out: &mut String, items: &[String]) {
    out.push('[');
    for (i, item) in items.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, item);
    }
    out.push(']');
}

fn val_type_str(vt: ValType) -> &'static str {
    match vt {
        ValType::Scalar => "scalar",
        ValType::HeapPtr => "heap_ptr",
        ValType::SmallInt => "small_int",
        ValType::Unknown => "unknown",
    }
}

fn prim_op_str(op: PrimOp) -> &'static str {
    match op {
        PrimOp::Add => "add",
        PrimOp::Sub => "sub",
        PrimOp::Mul => "mul",
        PrimOp::Div => "div",
        PrimOp::Mod => "mod",
        PrimOp::Neg => "neg",
        PrimOp::Eq => "eq",
        PrimOp::Ne => "ne",
        PrimOp::Lt => "lt",
        PrimOp::Le => "le",
        PrimOp::Gt => "gt",
        PrimOp::Ge => "ge",
        PrimOp::Append => "append",
        PrimOp::StrEq => "str_eq",
    }
}

fn handler_kind_str(k: HandlerKind) -> &'static str {
    match k {
        HandlerKind::TailResumptive => "tail_resumptive",
        HandlerKind::Abortive => "abortive",
        HandlerKind::GeneralCont => "general_cont",
    }
}

fn cycle_mode_str(m: CycleMode) -> &'static str {
    match m {
        CycleMode::StrictCycleError => "strict_cycle_error",
        CycleMode::Blackhole => "blackhole",
    }
}

fn purity_str(p: Purity) -> &'static str {
    match p {
        Purity::TotalPure => "total_pure",
        Purity::PartialPure => "partial_pure",
        Purity::ReadOnlyEffect => "read_only_effect",
        Purity::MutOrHostEffect => "mut_or_host_effect",
    }
}

fn write_ctor_json(out: &mut String, c: &FrontendCtor) {
    out.push_str("{\"name\":");
    push_json_str(out, &c.name);
    let _ = write!(
        out,
        ",\"tag\":{},\"arity\":{},\"field_names\":",
        c.tag, c.arity
    );
    push_str_array(out, &c.field_names);
    out.push_str(",\"field_types\":[");
    for (i, vt) in c.field_types.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, val_type_str(*vt));
    }
    out.push_str("]}");
}

fn write_builtin_json(out: &mut String, b: &FrontendBuiltin) {
    out.push_str("{\"name\":");
    push_json_str(out, &b.name);
    let kind_str = match b.kind {
        BuiltinKind::Div => "div",
        BuiltinKind::Stub => "stub",
    };
    let _ = write!(out, ",\"arity\":{},\"kind\":", b.arity);
    push_json_str(out, kind_str);
    out.push('}');
}

fn write_constraint_pred_json(out: &mut String, p: &ConstraintPred) {
    let (kind, var) = match p {
        ConstraintPred::GtZero(v) => ("gt_zero", v),
        ConstraintPred::GeZero(v) => ("ge_zero", v),
        ConstraintPred::NeZero(v) => ("ne_zero", v),
    };
    out.push_str("{\"kind\":");
    push_json_str(out, kind);
    out.push_str(",\"var\":");
    push_json_str(out, var);
    out.push('}');
}

fn write_func_json(out: &mut String, f: &FrontendFunc) {
    out.push_str("{\"name\":");
    push_json_str(out, &f.name);
    let _ = write!(out, ",\"is_pub\":{},\"params\":", f.is_pub);
    push_str_array(out, &f.params);
    out.push_str(",\"param_types\":[");
    for (i, vt) in f.param_types.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        push_json_str(out, val_type_str(*vt));
    }
    out.push_str("],\"ret_type\":");
    push_json_str(out, val_type_str(f.ret_type));
    out.push_str(",\"constraints\":");
    push_str_array(out, &f.constraints);
    out.push_str(",\"erased_params\":[");
    for (i, idx) in f.erased_params.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        let _ = write!(out, "{idx}");
    }
    out.push_str("],\"assumes\":[");
    for (i, a) in f.assumes.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_constraint_pred_json(out, a);
    }
    out.push_str("],\"body\":");
    write_expr_json(out, &f.body);
    out.push('}');
}

fn write_expr_array_json(out: &mut String, exprs: &[FrontendExpr]) {
    out.push('[');
    for (i, e) in exprs.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        write_expr_json(out, e);
    }
    out.push(']');
}

fn write_expr_json(out: &mut String, expr: &FrontendExpr) {
    match expr {
        FrontendExpr::Var(name) => {
            out.push_str("{\"kind\":\"var\",\"name\":");
            push_json_str(out, name);
            out.push('}');
        }
        FrontendExpr::IntLit(v) => {
            let _ = write!(out, "{{\"kind\":\"int\",\"value\":{v}}}");
        }
        FrontendExpr::BoolLit(b) => {
            let _ = write!(out, "{{\"kind\":\"bool\",\"value\":{b}}}");
        }
        FrontendExpr::StrLit(s) => {
            out.push_str("{\"kind\":\"str\",\"value\":");
            push_json_str(out, s);
            out.push('}');
        }
        FrontendExpr::UnitLit => {
            out.push_str("{\"kind\":\"unit\"}");
        }
        FrontendExpr::Erased => {
            out.push_str("{\"kind\":\"erased\"}");
        }
        FrontendExpr::Let {
            name,
            value,
            body,
            purity,
        } => {
            out.push_str("{\"kind\":\"let\",\"name\":");
            push_json_str(out, name);
            out.push_str(",\"value\":");
            write_expr_json(out, value);
            out.push_str(",\"body\":");
            write_expr_json(out, body);
            out.push_str(",\"purity\":");
            match purity {
                Some(p) => push_json_str(out, purity_str(*p)),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        FrontendExpr::LetThunk {
            name,
            cycle_mode,
            value,
            body,
        } => {
            out.push_str("{\"kind\":\"let_thunk\",\"name\":");
            push_json_str(out, name);
            out.push_str(",\"cycle_mode\":");
            push_json_str(out, cycle_mode_str(*cycle_mode));
            out.push_str(",\"value\":");
            write_expr_json(out, value);
            out.push_str(",\"body\":");
            write_expr_json(out, body);
            out.push('}');
        }
        FrontendExpr::Force(e) => {
            out.push_str("{\"kind\":\"force\",\"expr\":");
            write_expr_json(out, e);
            out.push('}');
        }
        FrontendExpr::Join {
            name,
            params,
            body,
            cont,
        } => {
            out.push_str("{\"kind\":\"join\",\"name\":");
            push_json_str(out, name);
            out.push_str(",\"params\":");
            push_str_array(out, params);
            out.push_str(",\"body\":");
            write_expr_json(out, body);
            out.push_str(",\"cont\":");
            write_expr_json(out, cont);
            out.push('}');
        }
        FrontendExpr::Jump { name, args } => {
            out.push_str("{\"kind\":\"jump\",\"name\":");
            push_json_str(out, name);
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            out.push('}');
        }
        FrontendExpr::Prim { op, args } => {
            out.push_str("{\"kind\":\"prim\",\"op\":");
            push_json_str(out, prim_op_str(*op));
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            out.push('}');
        }
        FrontendExpr::MakeCon {
            tag,
            ctor_name,
            fields,
        } => {
            let _ = write!(out, "{{\"kind\":\"make_con\",\"tag\":{tag},\"ctor_name\":");
            push_json_str(out, ctor_name);
            out.push_str(",\"fields\":");
            write_expr_array_json(out, fields);
            out.push('}');
        }
        FrontendExpr::Case {
            scrutinee,
            alts,
            default,
        } => {
            out.push_str("{\"kind\":\"case\",\"scrutinee\":");
            write_expr_json(out, scrutinee);
            out.push_str(",\"alts\":[");
            for (i, a) in alts.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                let _ = write!(out, "{{\"tag\":{},\"ctor_name\":", a.tag);
                push_json_str(out, &a.ctor_name);
                out.push_str(",\"bindings\":");
                push_str_array(out, &a.bindings);
                out.push_str(",\"body\":");
                write_expr_json(out, &a.body);
                out.push('}');
            }
            out.push_str("],\"default\":");
            match default {
                Some(d) => write_expr_json(out, d),
                None => out.push_str("null"),
            }
            out.push('}');
        }
        FrontendExpr::If {
            cond,
            then_br,
            else_br,
        } => {
            out.push_str("{\"kind\":\"if\",\"cond\":");
            write_expr_json(out, cond);
            out.push_str(",\"then\":");
            write_expr_json(out, then_br);
            out.push_str(",\"else\":");
            write_expr_json(out, else_br);
            out.push('}');
        }
        FrontendExpr::App {
            func,
            args,
            is_tail,
        } => {
            out.push_str("{\"kind\":\"app\",\"func\":");
            push_json_str(out, func);
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            let _ = write!(out, ",\"is_tail\":{is_tail}}}");
        }
        FrontendExpr::BuiltinCall { name, args } => {
            out.push_str("{\"kind\":\"builtin_call\",\"name\":");
            push_json_str(out, name);
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            out.push('}');
        }
        FrontendExpr::Closure { func, captures } => {
            out.push_str("{\"kind\":\"closure\",\"func\":");
            push_json_str(out, func);
            out.push_str(",\"captures\":");
            write_expr_array_json(out, captures);
            out.push('}');
        }
        FrontendExpr::CallClosure {
            closure,
            args,
            is_tail,
        } => {
            out.push_str("{\"kind\":\"call_closure\",\"closure\":");
            write_expr_json(out, closure);
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            let _ = write!(out, ",\"is_tail\":{is_tail}}}");
        }
        FrontendExpr::Perform { eff, op, args } => {
            out.push_str("{\"kind\":\"perform\",\"eff\":");
            match eff {
                Some(e) => push_json_str(out, e),
                None => out.push_str("null"),
            }
            out.push_str(",\"op\":");
            push_json_str(out, op);
            out.push_str(",\"args\":");
            write_expr_array_json(out, args);
            out.push('}');
        }
        FrontendExpr::Handle {
            body,
            handlers,
            ret,
        } => {
            out.push_str("{\"kind\":\"handle\",\"body\":");
            write_expr_json(out, body);
            out.push_str(",\"handlers\":[");
            for (i, h) in handlers.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str("{\"op\":");
                push_json_str(out, &h.op);
                out.push_str(",\"params\":");
                push_str_array(out, &h.params);
                out.push_str(",\"kind\":");
                push_json_str(out, handler_kind_str(h.kind));
                out.push_str(",\"body\":");
                write_expr_json(out, &h.body);
                out.push('}');
            }
            out.push_str("],\"ret\":");
            match ret {
                Some((v, rbody)) => {
                    out.push_str("{\"var\":");
                    push_json_str(out, v);
                    out.push_str(",\"body\":");
                    write_expr_json(out, rbody);
                    out.push('}');
                }
                None => out.push_str("null"),
            }
            out.push('}');
        }
        FrontendExpr::Resume(e) => {
            out.push_str("{\"kind\":\"resume\",\"expr\":");
            write_expr_json(out, e);
            out.push('}');
        }
        FrontendExpr::Assume { pred, body } => {
            out.push_str("{\"kind\":\"assume\",\"pred\":");
            write_constraint_pred_json(out, pred);
            out.push_str(",\"body\":");
            write_expr_json(out, body);
            out.push('}');
        }
    }
}
