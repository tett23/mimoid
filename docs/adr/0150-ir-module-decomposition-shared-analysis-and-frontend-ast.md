# ADR 0150: IR モジュール分割、共通解析マネージャ、および FrontendExpr と CoreExpr の表現整理

Status: accepted-pending

## 文脈

`mimoid` の中間表現とコード生成は機能拡張を重ねた結果、単一ファイルへの肥大化と重複実装が深刻化している。
実際、`crates/mimoid-ir/src/mcore.rs` は 12,838 行、`crates/mimoid-ir/src/mssa.rs` は 10,946 行、`crates/mimoid-wasm/src/wasm.rs` は 8,953 行に達し、さらに `FrontendExpr`（33 バリアント）と `CoreExpr`（33 バリアント）の型定義や走査処理が二重化している。

また、解析とデータ表現の重複がコンパイル速度と最適化品質の双方を低下させている。
`CoreExpr` は識別子をすべて `String` で保持し、パスごとに `BTreeMap<String, _>` や `BTreeSet<String>` を都度構築している。
`mSSA` 側では、生存区間解析（liveness）が 3 箇所に重複し、`break_cyclic_closure_letrecs` が `CoreProgram` を書き換える処理であるにもかかわらず `mssa.rs` へ混入して全関数を二重クローンしている。
さらに `analyze_local_allocs` の呼び出し位置が経路によって食い違い、バックエンド間でも同一ヘルパ関数が重複している。

本 ADR（ベースコミット `62d03302dff876ede46062a77f1f4e9089e2d7fb`）は、`.mcor` バイナリ互換を保つ `FrontendExpr` と最適化用 `CoreExpr` の式本体定義を共通化しつつ `CoreExpr` へ `SymId` とサイドテーブルを導入する設計を定める。
あわせて、肥大化した IR と Wasm の 3 ファイルをパス単位のサブモジュールへ分割し、`break_cyclic_closure_letrecs` の移設、`BitSet` ベースの共通解析マネージャ導入、`analyze_local_allocs` の配置統一、`vectorize_loops_ssa` の抽出、およびクレート間重複ヘルパの統合を規定する。
なお、`HostCall` と `Perform` の分離は [ADR 0144](0144-separate-host-call-from-algebraic-effects.md) が、単一セルサンクは [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) が、HLIR と LLIR の 2 層命令設計は [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) がそれぞれ担う。

## 調査した事項

### 1. `FrontendExpr` と `CoreExpr` の重複および `.mcor` 境界

`crates/mimoid-ir/src/frontend_ir.rs:120-237` の `FrontendExpr` と `crates/mimoid-ir/src/mcore.rs:108-225` の `CoreExpr` を比較した結果、両者はどちらも 33 バリアントを持ち、2 箇所だけ型が異なる構造であった。
一点目は、`FrontendExpr::FloatLit(f64)`（`frontend_ir.rs:133`）に対し `CoreExpr::FloatLit(u64)`（`mcore.rs:121`）である点である。
二点目は、`FrontendExpr::Let` が `purity: Option<Purity>`（`frontend_ir.rs:140`）を持つのに対し、`CoreExpr::Let` が `purity: Purity`（`mcore.rs:128`）を持つ点である。

加えて、`.mcor` バイナリ形式（`MCORE_IR_SCHEMA_VERSION = 1` および `MCORE_IR_SCHEMA_VERSION_V2 = 2`、`frontend_ir.rs:11-30`）の符号化（`to_binary_bytes`、`frontend_ir.rs:1651`）と復号化（`from_binary_bytes`、`frontend_ir.rs:1808`）は `FrontendCoreModule` と `FrontendExpr` を直接対象としている。
一方、`mcore.rs` 全体で `.clone()` が 285 回出現し、`CoreProgram.ctors`（`mcore.rs:308`）や `collect_reachable_ctors`（`mcore.rs:408`）、`collect_free_vars`（`mcore.rs:7062`）、`find_non_tail_recursive_targets`（`mcore.rs:10300`）などが文字列キーの `BTreeMap` と `BTreeSet` を多用している。
`crates/mimoid-ir/src/sym.rs:5,43,402` には外部依存のない `SymId(pub u32)`、`SymTable`、`SymMap`、および `BitSet` が既に実装されているが、`CoreExpr` 自体のフィールドは依然として `String` のままである。

### 2. 巨大ファイルの構成とパス分割の境界

`crates/mimoid-ir/src/mcore.rs`（12,838 行）、`crates/mimoid-ir/src/mssa.rs`（10,946 行）、および `crates/mimoid-wasm/src/wasm.rs`（8,953 行）のトップレベル定義を走査し、以下の責務区分を確認した。

- `mcore.rs`: 型定義（`10-348` 行）、公開入口と統計（`350-400` 行）、到達可能性刈り込み（`401-701` 行）、ハンドラ分類と純粋性伝播（`702-967` 行）、フェーズ 1 制御と消去および型クラス特化（`968-1314` 行）、代数的エフェクト解析と変換（`1315-7061` 行）、自由変数と呼び出し解析（`7062-7480` 行）、インライン展開とリネーム（`7481-7954` 行）、サンク沈降と正格化（`7955-8336` 行）、単純化（`8337-9925` 行）、末尾位置判定と CPS 変換（`9926-11479` 行）、レコード低下（`11480-12257` 行）、単体テスト（`12258-12838` 行）。
- `mssa.rs`: 既に `crates/mimoid-ir/src/mssa/cfg.rs`（224 行）と `crates/mimoid-ir/src/mssa/dce.rs`（79 行）のサブディレクトリが存在する一方、本体ファイルに `SsaInst` と `SsaTerm`（`36-416` 行）、Lowering 入口（`418-1607` 行）、`break_cyclic_closure_letrecs`（`1608-2050` 行）、値Lowering と共有 `Dup`（`2052-3153` 行）、CFG 命令ユーティリティと LICM と CSE と DCE（`3154-4601` 行）、`SmallInt` 解析と算術再結合（`4602-5150` 行）、トランポリン低下（`5151-5786` 行）、型推論と閉じられた構築子解析（`5818-6986` 行）、一様表現ボックス化と検証（`7002-8185` 行）、Perceus RC とトランポリン展開と一意性解析（`8186-9626` 行）、エスケープと局所確保解析（`9627-9991` 行）、ループ SIMD ベクトル化（`9992-10815` 行、うち `vectorize_loops_ssa` が `10005-10815` 行の 811 行）、およびプログラム副作用判定（`10819-10946` 行）が同居している。
- `wasm.rs`: パブリック API とフレーバ生成（`40-1287` 行）、ランタイム関数群 `build_rt_*`（`1377-5731` 行）、SSA 関数本体と構造化制御と命令出力（`5732-8365` 行）、WASI エントリ生成（`8366-8742` 行）、および `inspect_wasm_sizes` と LEB128 補助（`8743-8953` 行）。

### 3. `break_cyclic_closure_letrecs` の配置誤りと偽 `Cow` 二重クローン

`crates/mimoid-ir/src/mssa.rs:519` は `lower_to_ssa_profiled_with_worklist_and_simd` の先頭で `break_cyclic_closure_letrecs(core)`（`mssa.rs:2021-2050`）を呼び出している。
この関数は `CoreProgram` を書き換える処理であるにもかかわらず `mssa.rs` に置かれており、冒頭（`mssa.rs:2022-2026`）で全関数を `func_map: BTreeMap<String, CoreFunc>` にクローンし、続くループ（`mssa.rs:2031-2042`）でさらに全関数を `f_cloned = f.clone()` した後に、`!changed` の場合だけ `Cow::Borrowed(core)` を返す（`mssa.rs:2043-2045`）。
そのため、循環クロージャ `LetRec` を 1 件も含まないプログラムでも、毎回の SSA 下ろしで全 `CoreFunc` の 2 倍のクローンが発生する。

### 4. Liveness 重複、共通解析の不在、および `analyze_local_allocs` の配置ずれ

生存区間解析はリポジトリ内で 3 箇所に重複して実装されている。
第一に `crates/mimoid-ir/src/mssa.rs:2324-2345`（`insert_shared_dups` 内）が `Vec<BTreeSet<VReg>>` で後向きデータフロー計算を行っている。
第二に `crates/mimoid-ir/src/mssa.rs:9224-9262` の `compute_liveness` も `Vec<BTreeSet<VReg>>` で後向きデータフロー計算を行い、`insert_perceus_rc_in_func`（`mssa.rs:8600`）が命令毎の `live_after_inst: Vec<BTreeSet<VReg>>` を構築している。
第三に `crates/mimoid-native/src/lib.rs:301-319` が `BitSet`（`crates/mimoid-ir/src/sym.rs:402`）を用いてレジスタ割り付け用の生存区間解析を独立に実装している。

また、`analyze_local_allocs` の呼び出し順序が API 経路間で一致していない。
`mssa::lower_to_ssa`（`mssa.rs:424-426`）は `lower_to_ssa_profiled` の直後（`lower_trampolines` の前）に `analyze_local_allocs` を呼ぶのに対し、`src/lib.rs:419-448` の `compile_core_program_with_profile` は `lower_to_ssa_profiled_with_worklist_and_simd` の後に `lower_trampolines`（`432` 行）を挟み、その後に `analyze_local_allocs`（`446` 行）を実行する。

### 5. クレート間の重複ヘルパ関数

以下の 4 種の補助関数が複数ファイルに重複していることを確認した。

- `max_block_arg_count(func: &SsaFunc) -> usize`: `crates/mimoid-wasm/src/wasm.rs:6135`、`crates/mimoid-native/src/aarch64.rs:7325`、および `crates/mimoid-native/src/x86_64.rs:7533` に同一実装が存在する。
- `simd_block_lane_cost`: `crates/mimoid-wasm/src/wasm.rs:8098`（戻り値 `i64`）、`crates/mimoid-native/src/aarch64.rs:7274`（戻り値 `u64`）、および `crates/mimoid-native/src/x86_64.rs:7482`（戻り値 `i64`）に同一ロジックが存在する。
- Tarjan SCC の `strongconnect`: `crates/mimoid-ir/src/mcore.rs:10332`（`find_non_tail_recursive_targets` 内）と `crates/mimoid-ir/src/mssa.rs:1617`（`tarjan_sccs` 内）に重複している。
- バイナリおよび LEB128 読み取り: ULEB128 を `u32` へ復号する処理が `crates/mimoid-ir/src/frontend_ir.rs:3442`（`read_u32`）と `crates/mimoid-wasm/src/wasm.rs:8743`（`read_u32_leb_slice`）に存在する一方、`crates/mimoid-native/src/linker/input.rs:686` の `read_u32` は固定長 4 バイトのリトルエンディアン読み取りであり用途が異なる。

## 実装すること

### 1. `FrontendExpr` と `CoreExpr` の式本体共通化と `SymId` 導入

`.mcor` バイナリの互換性を守るため `FrontendExpr` と `CoreExpr` は論理的に別の型として維持したまま、共通 AST 定義（ジェネリック型 `ExprAst<Id, FloatRepr, LetPurity>` または宣言的マクロ `define_expr_ast!`）で 33 バリアントの式本体と共通木走査を共有する。
`FrontendExpr` は `(String, f64, Option<Purity>)` を用いて `frontend_ir.rs` の `.mcor` エンコーダとデコーダのバイナリ表現を一切変えない。
一方、`CoreExpr` は `(SymId, u64, Purity)` を用い、`CoreProgram` に `syms: SymTable` と `SymId` 添字のサイドテーブル（関数属性、構築子情報、名前参照、スコープ情報）を持たせて `mCore` パス内の文字列クローンと `BTreeMap<String, _>` 検索を置き換える。
`lower_frontend_core`（`frontend_ir.rs:1144`）で `String` を `SymTable` へインターンし、`core_expr_to_frontend`（`frontend_ir.rs:932`）および表示整形（`Display`）でのみ `SymId` を文字列へ戻す。

### 2. 巨大ファイル 3 本のパス単位モジュール分割

`crates/mimoid-ir/src/mcore.rs` を `crates/mimoid-ir/src/mcore/` 配下の 10 サブモジュールと `mod.rs` へ分割し、既存の公開 API を `mcore` モジュール直下から再エクスポートする。

| サブモジュール | 移設する主な責務と対象関数 |
| --- | --- |
| `mcore/ir.rs` | `CoreExpr`、`CoreFunc`、`CoreProgram`、`OptimizationStats`、`LowerError`、`Display` |
| `mcore/purity.rs` | `infer_expr_purity`、`infer_expr_purity_with_funcs`、`propagate_interprocedural_purity` |
| `mcore/effects.rs` | `program_has_effects`、`lower_algebraic_effects`、`analyze_program_effects`、証拠渡しおよび一般ハンドラ変換 |
| `mcore/inline.rs` | `inline_small_funcs`、`expr_node_count`、`rename_bound_vars` |
| `mcore/simplify.rs` | `simplify_core`、`simplify_case`、`fold_case_with_ctor`、`strip_erased_call_args`、`erase_unused_dependent_params`、`rewrite_bottom_up` |
| `mcore/thunk.rs` | `sink_conditional_thunks`、`strictify_thunks`、`unforce_var`、および `mssa.rs` から移設する `break_cyclic_closure_letrecs` |
| `mcore/tailrec.rs` | `mark_tail_positions`、`rewrite_non_tail_recursion`、`find_non_tail_recursive_targets`、CPS 変換 |
| `mcore/records.rs` | `lower_records`、`make_record_*` 補助関数群 |
| `mcore/prune.rs` | `prune_unreachable_funcs`、`collect_reachable_ctors`、`is_internal_ctor_name` |
| `mcore/analysis.rs` | `collect_free_vars`、`collect_free_vars_and_calls`、`collect_app_target_ids`、`occurs_in_expr`、`specialize_typeclasses` |

次に、`crates/mimoid-ir/src/mssa.rs` を既存の `cfg.rs` と `dce.rs` を含む `crates/mimoid-ir/src/mssa/` 配下のサブモジュール群へ分割する。
対象は `hlir`、`llir`、`types`、`boxing`、`ownership`、`uniqueness`、`rc`、`escape`、`trampoline`、`cfg`（既存 `cfg.rs` と `dce.rs`、さらに `if_convert_diamonds`、`licm_ssa`、`cse_ssa`、`prune_loop_block_args` を統合）、`simd`（`vectorize_loops_ssa` を抽出）、および `analysis`（共通 `BitSet` 解析マネージャ）である。
具体的な HLIR と LLIR の命令型分離は [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) に従い、本 ADR では対応するモジュール境界と公開再エクスポートを確立する。

さらに、`crates/mimoid-wasm/src/wasm.rs` を `crates/mimoid-wasm/src/wasm/` 配下の論理サブモジュール（`mod.rs`、`runtime_emit.rs`、`codegen.rs`、`entry.rs`、`inspect.rs`）へ分割し、`crates/mimoid-wasm/src/lib.rs` からの公開境界を維持する。

### 3. `break_cyclic_closure_letrecs` の移設と二重クローン撤廃

`break_cyclic_closure_letrecs` 関連一式（`mssa.rs:1666-2050`）を `crates/mimoid-ir/src/mcore/thunk.rs` へ移設し、`optimize_core_program_profiled`（および `--no-opt` 時も含む SSA 低下前準備）から `&mut CoreProgram` に対してインプレースで呼び出す。
実装では、最初に読み取り専用で対象候補を走査し、変形が必要な関数が見つからない場合は関数本体のクローンを 0 回で終了する。
変形が必要な関数が見つかった場合のみ、参照対象関数を `SymId` 索引配列で引き、変更対象関数だけを書き換えることで、`Cow` の擬似的な遅延コピーと全関数二重クローンを廃止する。

### 4. `BitSet` 共通解析マネージャの導入と `analyze_local_allocs` 配置統一

`crates/mimoid-ir/src/mssa/analysis.rs` に、RPO 順列、前駆と後続の隣接リスト、支配木（dominator tree）、Tarjan SCC、および `BitSet` ベースの後向き生存区間解析（`live_in: Vec<BitSet>`、`live_out: Vec<BitSet>`）を一元管理する `CfgAnalysis` を新設する。
このうち汎用的なグラフ解析（`tarjan_sccs` および `BitSet` 生存区間計算カーネル `compute_liveness_bitsets`）を `crates/mimoid-ir` から公開し、`mssa/ownership.rs`（旧 `mssa.rs:2324-2345`）、`mssa/rc.rs`（旧 `mssa.rs:9224-9262`）、および `crates/mimoid-native/src/lib.rs:301-319` の 3 重実装をすべて同一の `BitSet` 実装へ置き換える。
CFG または命令列を変更するパスは `CfgAnalysis::invalidate_cfg()` または `invalidate_liveness()` を呼び出し、変更が無い連続パス間では計算済み RPO、支配関係、および生存集合を再利用する。

あわせて、`analyze_local_allocs` の呼び出し位置を統一する。
`mssa::lower_to_ssa`（`mssa.rs:424-426`）から `lower_trampolines` 前の早期呼び出しを削除し、`compile_core_program_with_profile`（`src/lib.rs:446`）と同様に `lower_trampolines` の完了後に `analyze_local_allocs` を実行する単一のパイプライン順へ揃える（テスト用入口 `lower_to_ssa` でも必要に応じて `lower_trampolines` 相当後または同等の後段位置に統一し、挙動の乖離をなくす）。

### 5. `vectorize_loops_ssa` の分割とクレート間共通ヘルパ統合

811 行の単一関数 `vectorize_loops_ssa`（`mssa.rs:10005-10815`）を `mssa/simd.rs` へ移し、ループ構造抽出（`match_scalar_counted_loop`）、メモリと純粋性の安全性検証（`verify_vectorizable_loop`）、および SIMD IR 生成（`emit_vector_loop`）の 3 段階へ分割する。
また、クレート間で重複している次のヘルパを `crates/mimoid-ir` へ統合する。

- `max_block_arg_count(func: &SsaFunc) -> usize`（`wasm.rs:6135`、`aarch64.rs:7325`、`x86_64.rs:7533`）を `SsaFunc::max_block_arg_count(&self) -> usize`（または `mimoid_ir::mssa::max_block_arg_count`）へ統合する。
- `simd_block_lane_cost(bb: &SsaBlock) -> usize`（`wasm.rs:8098`、`aarch64.rs:7274`、`x86_64.rs:7482`）を `mimoid_ir::mssa::simd_block_lane_cost` へ統合し、各バックエンドで必要な幅（`u64` / `i64`）へ変換する。
- `strongconnect`（`mcore.rs:10332`、`mssa.rs:1617`）を `crates/mimoid-ir/src/sym.rs`（または `crates/mimoid-ir/src/analysis.rs`）の共通 `tarjan_sccs(adj: &[Vec<usize>]) -> Vec<Vec<usize>>` に統合する。
- スライスからの ULEB128 `u32` 復号（`frontend_ir.rs:3442` と `wasm.rs:8743`）を `crates/mimoid-ir` の共通 `read_uleb128_u32_slice`（または共通デコーダ）へ統合する（固定長 4 バイト LE 読み取りである `linker/input.rs:686` の `read_u32` とは責務を混同しない）。

## 実装しないこと

- `FrontendExpr` 自体の廃止および `.mcor` v1/v2 バイナリワイヤ形式の変更（既存の言語フロントエンド生成物とのバイナリ互換性を維持するため）。
- `FrontendExpr::Perform` からの `HostCall` 分離および `analyze_program_effects` アルゴリズム変更（[ADR 0144](0144-separate-host-call-from-algebraic-effects.md) の範囲とする）。
- サンク表現の単一セル化およびエスケープ関数限定アダプタ生成（[ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) の範囲とする）。
- `HLIR` と `LLIR` の命令型分割およびタグ付き即値の導入（[ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) の範囲とする）。
- 外部クレートへの依存追加（`Cargo.toml` の `[dependencies]` は空のまま維持する）。

## 型とデータ構造

`FrontendExpr` と `CoreExpr` で式本体を共有しつつ、識別子表現、浮動小数点表現、および `Let` 純粋性注釈を切り替えるパラメータ化構造は次のとおりである。

```rust
/// FrontendExpr と CoreExpr が共有する式本体（Id, FloatRepr, LetPurity をパラメータ化）
#[derive(Debug, Clone, PartialEq)]
pub enum ExprNode<Id, FloatRepr, LetPurity> {
    Var(Id),
    IntLit(i64),
    BoolLit(bool),
    StrLit(String),
    HostOpaqueLit { type_tag: String, handle: u64 },
    BigIntLit { neg: bool, words: Vec<u64> },
    FloatLit(FloatRepr),
    UnitLit,
    Erased,
    Let {
        name: Id,
        value: Box<Self>,
        body: Box<Self>,
        purity: LetPurity,
    },
    LetThunk {
        name: Id,
        cycle_mode: CycleMode,
        value: Box<Self>,
        body: Box<Self>,
    },
    LetRec {
        bindings: Vec<RecBindingNode<Id, FloatRepr, LetPurity>>,
        body: Box<Self>,
    },
    // ... 残りバリアントも同一形状で共有する（AltNode, HandlerNode を伴う）
}

pub type FrontendExpr = ExprNode<String, f64, Option<Purity>>;
pub type CoreExpr = ExprNode<SymId, u64, Purity>;
```

`CoreProgram` には `SymTable` と `SymId` ベースのサイドテーブルを持たせ、`mCore` パス内の文字列探索を配列索引へ置き換える。

```rust
#[derive(Debug, Clone)]
pub struct CoreProgram {
    pub syms: SymTable,
    pub funcs: Vec<CoreFunc>,
    pub func_by_sym: SymMap<usize>,
    pub ctors: SymMap<CtorInfo>,
    pub host_effects: Vec<CoreHostEffect>,
}

/// CFG 単位の共通解析キャッシュ（crates/mimoid-ir/src/mssa/analysis.rs）
pub struct CfgAnalysis {
    pub rpo_order: Vec<BlockId>,
    pub preds: Vec<Vec<BlockId>>,
    pub succs: Vec<Vec<BlockId>>,
    pub idom: Vec<Option<BlockId>>,
    pub live_in: Vec<BitSet>,
    pub live_out: Vec<BitSet>,
    cfg_valid: bool,
    liveness_valid: bool,
}
```

## 不変条件

- `I1`: 任意の `FrontendCoreModule` について、`FrontendExpr` を介した `.mcor` v1/v2 の符号化と復号化のバイト列はリファクタリング前後で 1 バイトも変わらない。
- `I2`: `lower_frontend_core` から `core_expr_to_frontend` への変換および `CoreProgram` の `Display` 出力は、`SymId` とサイドテーブル導入後も従来と同一の識別子名およびプログラム構造を復元する。
- `I3`: `break_cyclic_closure_letrecs` を `mcore` 側へ移設してインプレース化した結果、循環クロージャ `LetRec` を含まない入力に対する `CoreFunc` クローン回数は 0 回であり、循環クロージャ `LetRec` を含む入力の出力 `CoreProgram` は移設前と意味論的に同値である。
- `I4`: `CfgAnalysis` の `BitSet` 生存区間解析は、空 CFG、単一ブロック、到達不能ブロック、および分岐とループを含む任意の `SsaFunc` において、従来の `BTreeSet` 実装（`live_in` と `live_out`）と全仮想レジスタで集合一致し、CFG 変更後の再計算時も一貫した結果を返す。
- `I5`: クレート間へ統合した `max_block_arg_count`、`simd_block_lane_cost`、`tarjan_sccs`、および `read_uleb128_u32_slice` は、統合前の個別実装と全入力（空、単一要素、自己ループ、オーバーフロー境界）で同一の戻り値を返す。
- `I6`: `analyze_local_allocs` の配置統一後も、既存の全テストと `Cargo.toml` の `[dependencies]` 空制約が保たれる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空の `FrontendCoreModule` および全 33 バリアントを含む `.mcor` v1/v2 | `to_binary_bytes` と `from_binary_bytes` が従来と同一バイト列で往復する | I1 |
| 同名シャドーイングおよび多数の識別子を持つ `FrontendCoreModule` | `lower_frontend_core` 後に `SymId` 解決で元の名前と構造が一致する | I2 |
| 循環クロージャ `LetRec` 0 件の `CoreProgram` | `break_cyclic_closure_letrecs` による `CoreFunc` クローン 0 回で無変更通過 | I3 |
| 2 関数相互再帰の循環クロージャ `LetRec` を含む `CoreProgram` | `mcore` 移設後の出力が従来実装と同値に変換される | I3 |
| 0 ブロック、1 ブロック、到達不能ブロック、およびループを含む `SsaFunc` | `BitSet` 生存集合が `BTreeSet` 参照実装と全レジスタで一致する | I4 |
| 空ブロック引数の関数、各 `SimdWidth`/`SimdElem` 組合せ、6 バイト超の ULEB128 | 統合ヘルパが境界エラーまたは期待値と一致する | I5 |
| トランポリン低下対象とスタック局所確保対象を含む `CoreProgram` | `analyze_local_allocs` が単一箇所で正しく動作する | I6 |

## 受けいれ条件

- `A1`: `mcore.rs`、`mssa.rs`、および `wasm.rs` が仕様どおりサブモジュール化され、`crates/mimoid-ir/Cargo.toml`、`crates/mimoid-wasm/Cargo.toml`、およびルート `Cargo.toml` の `[dependencies]` が空のまま全ターゲットがコンパイルできる。
- `A2`: `I1` から `I6` を検証する単体テストと結合テスト（`adr0150_i1_...` から `adr0150_i6_...`）がすべて通過し、`cargo fmt --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、および `cargo test --workspace --locked --all-targets` が成功する。
- `A3`: `mcore` と `mssa` と `wasm` の公開 API 境界を利用する既存テストおよび 6 言語クレートに退行がない。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0150_i<番号>_` を先頭に付ける。

1. `adr0150_i1_mcor_v1_v2_wire_roundtrip_unchanged`: 既存の `.mcor` v1 および v2 フィクスチャと全 33 バリアント構成式を `to_binary_bytes` と `from_binary_bytes` で往復させ、バイト列と構造が一致することを確かめる。
2. `adr0150_i2_core_symid_side_tables_preserve_names`: `lower_frontend_core` と `core_expr_to_frontend` と `Display` を通し、シャドーイングを含むプログラムでも識別子復元が一致することを確かめる。
3. `adr0150_i3_break_cyclic_closure_letrecs_in_mcore`: 循環クロージャ `LetRec` なしの入力でクローンや余分な関数生成が起きないことと、相互再帰クロージャ `LetRec` ありの入力で非循環化が正しく動くことを確かめる。
4. `adr0150_i4_cfg_analysis_bitset_liveness_and_invalidation`: 空、単一、到達不能、およびループあり CFG について `CfgAnalysis` の `BitSet` liveness が参照計算と一致することと、ブロック追加後の無効化で再計算されることを確かめる。
5. `adr0150_i5_shared_helpers_tarjan_simd_and_uleb128`: `tarjan_sccs`、`max_block_arg_count`、`simd_block_lane_cost`、および ULEB128 境界読み取りの同値性と異常系を確かめる。
6. `adr0150_i6_unified_analyze_local_allocs_pipeline`: `lower_to_ssa` 経路とコンパイラ本線の双方でトランポリン低下後の局所確保判定が一貫することを確かめる。
7. 全体確認（`A1`、`A2`、`A3`）: `cargo test --workspace --locked --all-targets` および全言語クレートのテストを実行して通過を確かめる。

## トレードオフ

### 利点

- 30,000 行超の巨大ファイル 3 本を責務単位のサブモジュールへ分解することで、最適化パス間の依存境界が明確になり、変更時の認知負荷とレビュー範囲を大幅に抑えられる。
- `FrontendExpr` の `.mcor` 互換性を一切壊さずに `CoreExpr` の `SymId` 化とサイドテーブル化を進められ、文字列のクローンと `BTreeMap<String, _>` 検索の過半を削減できる。
- `BitSet` ベースの `CfgAnalysis` と共通グラフおよび ULEB128 ヘルパの一本化により、重複保守と 3 箇所の実装乖離を防げる。

### リスクと緩和策

- `CoreExpr` の識別子を `String` から `SymId` へ変更する影響は、`crates/mimoid-ir` 外の統合テスト（直接 `CoreExpr::Var("x".to_owned())` を構築するテスト）にも波及し得る。
  これに対しては、`mcore::ir` にテストおよびビルダー補助（`SymTable` 付き構築ヘルパ）を用意して段階的に移行する。
- モジュール分割時に `pub(crate)` や公開再エクスポートの漏れで外部テストがコンパイル失敗する可能性がある。
  分割後も `mcore`、`mssa`、`wasm` のトップレベル `mod.rs` で既存公開シンボルを再エクスポートし、`--all-targets` ビルドで検証する。

## 参考文献

- `tett23/mimoid` コミット `62d03302dff876ede46062a77f1f4e9089e2d7fb`（`crates/mimoid-ir/src/{frontend_ir.rs,mcore.rs,mssa.rs,sym.rs}`、`crates/mimoid-wasm/src/wasm.rs`、`crates/mimoid-native/src/{lib.rs,aarch64.rs,x86_64.rs,linker/input.rs}`、`src/lib.rs`）
- [IR、最適化、ランタイム、アーキテクチャおよびホットスポット監査（2026-12-19）](../research/2026-12-19-ir-architecture-and-hotspot-audit.md)
- [ADR 0011](0011-frontend-core-ir-boundary.md)、[ADR 0016](0016-binary-mcore-ir-and-crate-api.md)、[ADR 0031](0031-symbol-interning-and-dense-compiler-tables.md)、[ADR 0098](0098-general-loop-auto-simd-vectorization.md)
- [ADR 0144](0144-separate-host-call-from-algebraic-effects.md)、[ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md)、[ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md)
- `dotfiles ADR 0124`（不変条件と受けいれ条件およびテスト名の規則）
