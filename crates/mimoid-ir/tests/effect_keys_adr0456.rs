//! Root ADR 0456: effect keys in the MCOR v2 frontend contract.

use mimoid_ir::builtins::ValType;
use mimoid_ir::frontend_ir::{
    EffectKeyArgExpr, EffectKeyExpr, EffectKeyMatchExpr, FrontendCoreModule, FrontendExpr,
    FrontendFunc, FrontendHandler, HandlerKind, InlineHint, LiteralIdentity,
    MCORE_BIN_FLAG_EFFECT_KEYS_V2, MCORE_IR_SCHEMA_VERSION_V2,
};
use std::collections::BTreeSet;

fn function(body: FrontendExpr) -> FrontendFunc {
    FrontendFunc {
        name: "main".to_owned(),
        is_pub: true,
        params: Vec::new(),
        param_types: Vec::new(),
        ret_type: ValType::Scalar,
        constraints: Vec::new(),
        erased_params: BTreeSet::new(),
        unique_params: BTreeSet::new(),
        assumes: Vec::new(),
        inline_hint: InlineHint::None,
        body,
    }
}

fn module(body: FrontendExpr) -> FrontendCoreModule {
    FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2,
        source_lang: Some("emet".to_owned()),
        ctors: Vec::new(),
        builtins: Vec::new(),
        host_effects: Vec::new(),
        funcs: vec![function(body)],
        origins: Vec::new(),
        cafs: Vec::new(),
    }
}

fn tagged_key() -> EffectKeyExpr<FrontendExpr> {
    EffectKeyExpr {
        effect: "Tagged".to_owned(),
        args: vec![EffectKeyArgExpr::Type {
            origin: "std".to_owned(),
            name: "List".to_owned(),
            args: vec![EffectKeyArgExpr::Literal(LiteralIdentity::String(
                "text".to_owned(),
            ))],
        }],
    }
}

#[test]
fn adr0456_i4_a1_mcor_roundtrip_preserves_effect_keys() {
    let key = tagged_key();
    let body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Perform {
            eff: Some("Tagged".to_owned()),
            op: "ask".to_owned(),
            effect_key: Some(key.clone()),
            args: vec![FrontendExpr::IntLit(1)],
        }),
        handlers: vec![FrontendHandler {
            op: "ask".to_owned(),
            effect_match: Some(EffectKeyMatchExpr::Exact(key)),
            params: vec!["answer".to_owned()],
            kind: HandlerKind::TailResumptive,
            body: FrontendExpr::Resume(Box::new(FrontendExpr::Var("answer".to_owned()))),
        }],
        ret: None,
    };
    let original = module(body);
    let binary = original.to_binary_bytes();
    let flags = u16::from_le_bytes([binary[6], binary[7]]);
    assert_ne!(flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2, 0);
    let decoded =
        FrontendCoreModule::from_binary_bytes(&binary).expect("decode key-bearing module");
    assert_eq!(decoded, original);
    assert_eq!(decoded.to_binary_bytes(), binary);
}

#[test]
fn adr0456_i4_a1_bad_evidence_index_is_rejected() {
    let key = EffectKeyExpr {
        effect: "Tagged".to_owned(),
        args: vec![EffectKeyArgExpr::EvidenceParam(0)],
    };
    let candidate = module(FrontendExpr::Perform {
        eff: Some("Tagged".to_owned()),
        op: "ask".to_owned(),
        effect_key: Some(key),
        args: Vec::new(),
    });
    let error = candidate.validate_structural().unwrap_err();
    assert!(error.contains("EffectWitness parameter"), "{error}");
}

#[test]
fn adr0456_i4_a1_legacy_mcor_stays_compatible() {
    let mut original = module(FrontendExpr::Perform {
        eff: Some("Count".to_owned()),
        op: "tick".to_owned(),
        effect_key: None,
        args: Vec::new(),
    });
    original.schema_version = 1;
    let binary = original.to_binary_bytes();
    let flags = u16::from_le_bytes([binary[6], binary[7]]);
    assert_eq!(flags & MCORE_BIN_FLAG_EFFECT_KEYS_V2, 0);
    let decoded =
        FrontendCoreModule::from_binary_bytes(&binary).expect("decode old-form operation");
    assert_eq!(decoded, original);
}

#[test]
fn adr0456_a1_effect_wide_and_value_witness_roundtrip() {
    let arg = EffectKeyArgExpr::FromValue {
        value: Box::new(FrontendExpr::Var("tag".to_owned())),
        kind: mimoid_ir::frontend_ir::LiteralKind::String,
    };
    let key = EffectKeyExpr {
        effect: "File".to_owned(),
        args: vec![arg.clone()],
    };
    let body = FrontendExpr::Handle {
        body: Box::new(FrontendExpr::Perform {
            eff: Some("File".to_owned()),
            op: "read".to_owned(),
            effect_key: Some(key),
            args: Vec::new(),
        }),
        handlers: vec![FrontendHandler {
            op: "read".to_owned(),
            effect_match: Some(EffectKeyMatchExpr::EffectWide("File".to_owned())),
            params: Vec::new(),
            kind: HandlerKind::TailResumptive,
            body: FrontendExpr::MakeEffectWitness { arg },
        }],
        ret: None,
    };
    let mut original = module(body);
    original.funcs[0].is_pub = false;
    original.funcs[0].params = vec!["tag".to_owned()];
    original.funcs[0].param_types = vec![ValType::Scalar];
    original.validate_structural().unwrap();
    let bytes = original.to_binary_bytes();
    let decoded = FrontendCoreModule::from_binary_bytes(&bytes).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(decoded.to_binary_bytes(), bytes);
}

#[test]
fn adr0456_a1_unsupported_value_kind_and_public_witness_are_rejected() {
    let mut invalid_kind = module(FrontendExpr::MakeEffectWitness {
        arg: EffectKeyArgExpr::FromValue {
            value: Box::new(FrontendExpr::Var("value".to_owned())),
            kind: mimoid_ir::frontend_ir::LiteralKind::Tuple,
        },
    });
    invalid_kind.funcs[0].params = vec!["value".to_owned()];
    invalid_kind.funcs[0].param_types = vec![ValType::Scalar];
    assert!(
        invalid_kind
            .validate_structural()
            .unwrap_err()
            .contains("tuple effect witness conversion requires element witnesses")
    );

    let mut public_witness = module(FrontendExpr::UnitLit);
    public_witness.funcs[0].params = vec!["witness".to_owned()];
    public_witness.funcs[0].param_types = vec![ValType::EffectWitness];
    assert!(
        public_witness
            .validate_structural()
            .unwrap_err()
            .contains("public function")
    );
}

#[test]
fn adr0456_a1_nested_evidence_param_uses_absolute_parameter_index() {
    let mut original = module(FrontendExpr::Perform {
        eff: Some("Tagged".to_owned()),
        op: "ask".to_owned(),
        effect_key: Some(EffectKeyExpr {
            effect: "Tagged".to_owned(),
            args: vec![EffectKeyArgExpr::Type {
                origin: "std".to_owned(),
                name: "List".to_owned(),
                args: vec![EffectKeyArgExpr::EvidenceParam(1)],
            }],
        }),
        args: Vec::new(),
    });
    original.funcs[0].is_pub = false;
    original.funcs[0].params = vec!["unused".to_owned(), "witness".to_owned()];
    original.funcs[0].param_types = vec![ValType::Scalar, ValType::EffectWitness];
    original.validate_structural().unwrap();
    let bytes = original.to_binary_bytes();
    let decoded = FrontendCoreModule::from_binary_bytes(&bytes).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(decoded.to_binary_bytes(), bytes);
}

#[test]
fn adr0456_a1_runtime_witness_is_rejected_by_frontend_validation() {
    let mut invalid = module(FrontendExpr::MakeEffectWitness {
        arg: EffectKeyArgExpr::RuntimeWitness(Box::new(FrontendExpr::Var("value".to_owned()))),
    });
    invalid.funcs[0].params = vec!["value".to_owned()];
    invalid.funcs[0].param_types = vec![ValType::Scalar];
    assert!(
        invalid
            .validate_structural()
            .unwrap_err()
            .contains("not valid in frontend IR")
    );
}

#[test]
fn adr0456_a1_internal_witness_constructor_collision_is_rejected() {
    let mut keyed = module(FrontendExpr::MakeEffectWitness {
        arg: EffectKeyArgExpr::Literal(LiteralIdentity::Int("1".to_owned())),
    });
    keyed.funcs[0].is_pub = false;
    keyed.ctors.push(mimoid_ir::frontend_ir::FrontendCtor {
        name: "UserCtor".to_owned(),
        tag: 0x454b_4559,
        arity: 0,
        field_names: Vec::new(),
        field_types: Vec::new(),
    });
    assert!(
        keyed
            .validate_structural()
            .unwrap_err()
            .contains("conflicts with the internal effect witness")
    );

    let mut legacy = keyed.clone();
    legacy.funcs[0].body = FrontendExpr::UnitLit;
    legacy.validate_structural().unwrap();
}

#[test]
fn adr0456_a1_malformed_key_binary_is_diagnosed() {
    let original = module(FrontendExpr::Perform {
        eff: Some("Tagged".to_owned()),
        op: "ask".to_owned(),
        effect_key: Some(tagged_key()),
        args: Vec::new(),
    });
    let bytes = original.to_binary_bytes();
    assert!(FrontendCoreModule::from_binary_bytes(&bytes[..bytes.len() - 1]).is_err());
    let mut unknown_flag = bytes;
    unknown_flag[7] |= 0x80;
    assert!(
        FrontendCoreModule::from_binary_bytes(&unknown_flag)
            .unwrap_err()
            .contains("unsupported mcore-ir v2 binary flags")
    );
}

#[test]
fn adr0456_a1_tuple_and_normalized_rational_value_roundtrip() {
    let mut original = module(FrontendExpr::MakeEffectWitness {
        arg: EffectKeyArgExpr::Tuple(vec![
            EffectKeyArgExpr::Literal(LiteralIdentity::Int("3".to_owned())),
            EffectKeyArgExpr::FromValue {
                value: Box::new(FrontendExpr::Var("rational_text".to_owned())),
                kind: mimoid_ir::frontend_ir::LiteralKind::Rational,
            },
            EffectKeyArgExpr::Tuple(vec![EffectKeyArgExpr::Literal(LiteralIdentity::Char('x'))]),
        ]),
    });
    original.funcs[0].is_pub = false;
    original.funcs[0].params = vec!["rational_text".to_owned()];
    original.funcs[0].param_types = vec![ValType::HeapPtr];
    original.validate_structural().unwrap();
    let bytes = original.to_binary_bytes();
    let decoded = FrontendCoreModule::from_binary_bytes(&bytes).unwrap();
    assert_eq!(decoded, original);
    assert_eq!(decoded.to_binary_bytes(), bytes);
}

#[test]
fn adr0456_a1_witness_value_type_requires_binary_flag() {
    let mut module = module(FrontendExpr::UnitLit);
    module.funcs[0].is_pub = false;
    module.funcs[0].params = vec!["witness".to_owned()];
    module.funcs[0].param_types = vec![ValType::EffectWitness];
    let mut bytes = module.to_binary_bytes();
    assert_ne!(bytes[7] & 0x04, 0);
    bytes[7] &= !0x04;
    assert!(
        FrontendCoreModule::from_binary_bytes(&bytes)
            .unwrap_err()
            .contains("requires the effect-keys binary flag")
    );
}
