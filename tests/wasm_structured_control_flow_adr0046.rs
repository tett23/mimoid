use mimoid::builtins::ValType;
use mimoid::mcore::{CoreHostEffect, IntKind, PrimOp, Purity};
use mimoid::mssa::{SsaBlock, SsaFunc, SsaInst, SsaProgram, SsaTerm};
use mimoid::wasm::emit_wasm_with_options;
use mimoid::{AbiFuncSig, AbiManifest, CompileOptions, EmitKind, MeteringMode};
use std::io::Write as _;
use std::process::{Command, Stdio};

fn block(id: usize, params: &[usize], insts: Vec<SsaInst>, term: SsaTerm) -> SsaBlock {
    SsaBlock {
        id,
        params: params.to_vec(),
        insts,
        term,
    }
}

fn br(target: usize, args: &[usize]) -> SsaTerm {
    SsaTerm::Br {
        target,
        args: args.to_vec(),
    }
}

fn cond_br(cond: usize, yes: (usize, &[usize]), no: (usize, &[usize])) -> SsaTerm {
    SsaTerm::CondBr {
        cond,
        then_target: yes.0,
        then_args: yes.1.to_vec(),
        else_target: no.0,
        else_args: no.1.to_vec(),
    }
}

fn function(name: &str, params: &[usize], num_vregs: usize, blocks: Vec<SsaBlock>) -> SsaFunc {
    SsaFunc {
        name: name.to_owned(),
        is_pub: true,
        params: params.to_vec(),
        borrowed_params: Default::default(),
        unique_params: Default::default(),
        returns_bounce: false,
        step_func: None,
        blocks,
        num_vregs,
        vreg_types: vec![ValType::Scalar; num_vregs],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
    }
}

fn host_call(name: &str, src: usize, dst: usize) -> SsaInst {
    SsaInst::HostCall {
        dst,
        eff: None,
        op: name.to_owned(),
        import_module: Some("test".to_owned()),
        import_name: Some(name.to_owned()),
        args: vec![src],
        arg_types: vec![ValType::Scalar],
        ret_type: ValType::Scalar,
        purity: Purity::MutOrHostEffect,
        metered: false,
    }
}

fn program() -> SsaProgram {
    let diamond = function(
        "diamond",
        &[0, 1, 2],
        8,
        vec![
            block(0, &[], vec![], cond_br(0, (1, &[1]), (2, &[2]))),
            block(1, &[3], vec![host_call("left", 3, 4)], br(3, &[4])),
            block(2, &[5], vec![host_call("right", 5, 6)], br(3, &[6])),
            block(3, &[7], vec![], SsaTerm::Return { val: 7 }),
        ],
    );
    let choice = function(
        "choice",
        &[0],
        2,
        vec![
            block(0, &[], vec![], cond_br(0, (1, &[0]), (2, &[]))),
            block(1, &[1], vec![], SsaTerm::Return { val: 1 }),
            block(2, &[], vec![], SsaTerm::Trap),
        ],
    );
    let rotating_loop = function(
        "rotatingLoop",
        &[0, 1, 2],
        9,
        vec![
            block(0, &[], vec![], br(1, &[0, 1, 2])),
            block(1, &[3, 4, 5], vec![], cond_br(3, (2, &[]), (3, &[4]))),
            block(
                2,
                &[],
                vec![
                    SsaInst::ConstInt { dst: 6, val: 1 },
                    SsaInst::BinOp {
                        dst: 7,
                        op: PrimOp::Sub,
                        kind: IntKind::Unresolved,
                        lhs: 3,
                        rhs: 6,
                    },
                ],
                br(1, &[7, 5, 4]),
            ),
            block(3, &[8], vec![], SsaTerm::Return { val: 8 }),
        ],
    );
    let complex = function(
        "complex",
        &[0, 1],
        2,
        vec![
            block(0, &[], vec![], cond_br(0, (1, &[]), (2, &[]))),
            block(1, &[], vec![], br(2, &[])),
            block(2, &[], vec![], cond_br(1, (1, &[]), (3, &[]))),
            block(3, &[], vec![], SsaTerm::Return { val: 0 }),
        ],
    );
    let host_effects = ["left", "right"]
        .into_iter()
        .map(|name| CoreHostEffect {
            eff: None,
            op: name.to_owned(),
            params: vec![ValType::Scalar],
            ret: ValType::Scalar,
            purity: Purity::MutOrHostEffect,
            import_module: Some("test".to_owned()),
            import_name: Some(name.to_owned()),
            metered: false,
        })
        .collect();
    SsaProgram {
        closure_cycles: Default::default(),
        origins: Vec::new(),
        thunk_origins: Default::default(),
        cafs: Vec::new(),
        funcs: vec![diamond, choice, rotating_loop, complex],
        ctors: Default::default(),
        host_effects,
        reachable_ctors: None,
    }
}

fn emit(optimize: bool, metering: MeteringMode) -> Vec<u8> {
    let mut opts = CompileOptions {
        emit: EmitKind::StaticLib,
        optimize,
        ..CompileOptions::default()
    };
    opts.limits.metering = metering;
    let program = program();
    let abi = AbiManifest {
        exports: program
            .funcs
            .iter()
            .map(|func| AbiFuncSig {
                name: func.name.clone(),
                params: vec![ValType::Scalar; func.params.len()],
                ret: func.ret_type,
            })
            .collect(),
        ..AbiManifest::default()
    };
    emit_wasm_with_options(&program, &opts, &abi).unwrap()
}

fn read_u32(bytes: &mut &[u8]) -> usize {
    let mut value = 0;
    for shift in (0..35).step_by(7) {
        let (&byte, rest) = bytes.split_first().unwrap();
        *bytes = rest;
        value |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
    }
    panic!("invalid u32 LEB")
}

fn section(wasm: &[u8], target: u8) -> &[u8] {
    let mut remaining = &wasm[8..];
    while let Some((&id, rest)) = remaining.split_first() {
        remaining = rest;
        let size = read_u32(&mut remaining);
        let (payload, rest) = remaining.split_at(size);
        if id == target {
            return payload;
        }
        remaining = rest;
    }
    panic!("missing Wasm section {target}");
}

fn fixture_bodies(wasm: &[u8]) -> [&[u8]; 4] {
    let imports = read_u32(&mut section(wasm, 2)); // All fixture imports are functions.
    let names = [
        b"diamond".as_slice(),
        b"choice",
        b"rotatingLoop",
        b"complex",
    ];
    let mut exports = section(wasm, 7);
    let mut indices = [usize::MAX; 4];
    for _ in 0..read_u32(&mut exports) {
        let size = read_u32(&mut exports);
        let (name, rest) = exports.split_at(size);
        let (&kind, rest) = rest.split_first().unwrap();
        exports = rest;
        let index = read_u32(&mut exports);
        if kind == 0
            && let Some(slot) = names.iter().position(|candidate| *candidate == name)
        {
            indices[slot] = index - imports;
        }
    }

    let mut remaining = section(wasm, 10);
    let mut bodies = [&[][..]; 4];
    for index in 0..read_u32(&mut remaining) {
        let size = read_u32(&mut remaining);
        let (body, rest) = remaining.split_at(size);
        remaining = rest;
        if let Some(slot) = indices.iter().position(|&candidate| candidate == index) {
            bodies[slot] = body;
        }
    }
    assert!(bodies.iter().all(|body| !body.is_empty()));
    bodies
}

fn has_dispatch(body: &[u8], block_count: u8) -> bool {
    // The dispatcher emits a br_table whose entries are 0..block_count, then
    // default depth 0. The fixture uses no other br_table instructions.
    let mut table = vec![0x0e, block_count];
    table.extend(0..block_count);
    table.push(0);
    body.windows(table.len()).any(|window| window == table)
}

#[test]
fn adr0046_a1_optimization_witness() {
    let wasm = emit(true, MeteringMode::Disabled);
    let [diamond, choice, rotating_loop, complex] = fixture_bodies(&wasm);
    assert!(!has_dispatch(diamond, 4));
    assert!(!has_dispatch(choice, 3));
    assert!(!has_dispatch(rotating_loop, 4));
    assert!(has_dispatch(complex, 4));
}

#[test]
fn adr0046_i2_i3_modes_and_abi() {
    let optimized = emit(true, MeteringMode::Disabled);
    for (optimize, metering) in [
        (false, MeteringMode::Disabled),
        (true, MeteringMode::Aggregated),
        (true, MeteringMode::Exact),
    ] {
        let wasm = emit(optimize, metering);
        for (body, blocks) in fixture_bodies(&wasm).into_iter().zip([4, 3, 4, 4]) {
            assert!(has_dispatch(body, blocks), "{optimize}, {metering:?}");
        }
        assert_eq!(section(&wasm, 2), section(&optimized, 2));
    }
    let baseline = emit(false, MeteringMode::Disabled);
    assert_eq!(section(&baseline, 0), section(&optimized, 0));
}

#[test]
fn adr0046_i1_boundary_semantics() {
    if !Command::new("node")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
    {
        return;
    }
    let script = r#"
        const assert = require('node:assert/strict');
        const { readFileSync } = require('node:fs');
        const input = readFileSync(0);
        const split = 4 + input.readUInt32LE(0);
        for (const code of [input.subarray(4, split), input.subarray(split)]) {
            const trace = [];
            const module = new WebAssembly.Module(code);
            const { exports } = new WebAssembly.Instance(module, { test: {
                left(x) { trace.push(['left', x]); return x + 10n; },
                right(x) { trace.push(['right', x]); return x - 10n; },
            } });
            assert.deepEqual(WebAssembly.Module.imports(module), [
                { module: 'test', name: 'left', kind: 'function' },
                { module: 'test', name: 'right', kind: 'function' },
            ]);
            assert.equal(exports.diamond(-1n, 4n, 7n), 14n);
            assert.equal(exports.diamond(0n, 4n, 7n), -3n);
            assert.deepEqual(trace, [['left', 4n], ['right', 7n]]);
            assert.equal(exports.choice(-1n), -1n);
            assert.throws(() => exports.choice(0n), WebAssembly.RuntimeError);
            for (const [times, expected] of [[0n, 10n], [1n, 20n], [2n, 10n], [5n, 20n]]) {
                assert.equal(exports.rotatingLoop(times, 10n, 20n), expected);
            }
            assert.equal(exports.complex(0n, 0n), 0n);
            assert.equal(exports.complex(1n, 0n), 1n);
        }
    "#;
    let baseline = emit(false, MeteringMode::Disabled);
    let optimized = emit(true, MeteringMode::Disabled);
    let mut node = Command::new("node")
        .args(["-e", script])
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut stdin = node.stdin.take().unwrap();
        stdin
            .write_all(&u32::try_from(baseline.len()).unwrap().to_le_bytes())
            .unwrap();
        stdin.write_all(&baseline).unwrap();
        stdin.write_all(&optimized).unwrap();
    }
    let output = node.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
