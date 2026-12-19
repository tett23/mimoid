# ADR 0144: ホスト呼び出しと代数的エフェクトの分離およびエフェクト解析の BitSet 化

Status: accepted-pending

## 文脈

現在の `mimoid` は、外部ホスト関数呼び出し（I/O）と代数的エフェクトの要求をいずれも `FrontendExpr::Perform` および `CoreExpr::Perform` で表している。
その結果、言語フロントエンドが `Handle` を 1 件も発行しないプログラムであっても、コンパイラのエフェクト解析パス `lower_algebraic_effects` が常に起動し、コンパイル時間の大部分を消費している。

さらに、`analyze_program_effects` の内部実装はクロージャ辺の収集中に AST の `Vec<CoreExpr>` を全件クローンし、データフロー不動点ループで AST ノードごとに新規 `BTreeSet<String>` を確保している。
本 ADR は、`HostCall` と代数的エフェクト `Perform` を IR レベルで分離し、`Handle` が存在しない場合に `lower_algebraic_effects` を即座にスキップできるようにするとともに、エフェクト解析の AST クローンおよびノード毎の集合確保を撤廃する設計を定める。

## 調査した事項

`tett23/mimoid`（`1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）のソースコードおよび計測ログ（`/tmp/mimoid-audit-2026-12-19/`）を確認した結果は次のとおりである。

### 1. フロントエンドおよび IR における `Perform` 混同

`crates/mimoid-ir/src/frontend_ir.rs:200-204` の `FrontendExpr::Perform` と `crates/mimoid-ir/src/mcore.rs:188-192` の `CoreExpr::Perform` は、代数的エフェクト操作だけでなくホストランタイム呼び出しにも共用されている。
`crates/mimoid-ir/src/frontend_ir.rs:1405-1409` の `lower_frontend_expr` は `FrontendExpr::Perform` をそのまま `CoreExpr::Perform` へ変換する。

各フロントエンドでの実際の利用箇所は次のとおりである。

- `languages/haskell/src/lower.rs:217-292, 1469`: `rt_does_file_exist`、`rt_path_is_symlink`、`rt_file_size`、`rt_read_file_into`、`rt_hget_some_into`、`rt_hput_bytes`、および `rt_putstr` を `perform(None, "rt_...", ...)` または `rt_putstr(...)` 経由で `FrontendExpr::Perform` として発行している。
- `languages/common/src/ir.rs:388-413`: `perform`、`rt_putstr`、および `rt_println` がすべて `FrontendExpr::Perform` を生成しており、`languages/koka/src/externs.rs:1371`、`languages/ocaml/src/lower.rs:3583-3739`、および `languages/idris2/src/lower.rs:1971, 1983` もコンソール出力にこれらを呼び出している。
- `crates/mimoid-ir/src/mssa.rs:2939-2965`: `lower_algebraic_effects` を通過して残存した `CoreExpr::Perform` は、`find_host_effect(b.host_effects, eff.as_deref(), op)` で照合され、`SsaInst::HostCall` へ変換されている。

### 2. `program_has_effects` の過剰起動とコンパイル時間の実測値

`crates/mimoid-ir/src/mcore.rs:1364-1453` の `program_has_effects` は、`CoreExpr::Perform { .. } | CoreExpr::Handle { .. }`（`:1371`）のいずれか 1 件でも見つかると `true` を返す。
`crates/mimoid-ir/src/mcore.rs:1460-1463` の `lower_algebraic_effects` は、`program_has_effects` が `true` の場合に無条件で `analyze_program_effects(program)` を実行する。

`PegHsEntryDirect.hs`（`tett23/peg-hs` コミット `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`）をコンパイルした際の実測値は次のとおりである。

- `peghs_direct` `nat_opt`（`total_us = 17,703,089`、`17.70s`）において、`lower_algebraic_effects_us` は `13,689,293`（`13.69s`、全体の `77.3%`）を占めた。
- `peghs_direct` `nat_noopt`（`total_us = 60,216,877`、`60.22s`）において、`lower_algebraic_effects_us` は `37,451,925`（`37.45s`、全体の `62.2%`）を占めた。
- 同プログラムにおける `Handle` の件数は 0 件（`tail_resumptive_handlers = 0`、`general_cont_handlers = 0`）であり、代数的エフェクトの変換自体は 1 箇所も発生していなかった。

### 3. `analyze_program_effects` 内のクローンと集合確保

`crates/mimoid-ir/src/mcore.rs:1759-1854` の `collect_call_edges_for_closures` は、`CoreExpr::App`（`:1765`）および `CoreExpr::Closure`（`:1771`）ごとに `func.clone()` と `args.clone()` または `captures.clone()` を実行し、`Vec<(String, Vec<CoreExpr>)>` へ AST 部分木を複製している。
しかし、呼び出し元の `compute_fn_closure_targets_with_metrics`（`:1913-1934`）がその引数ベクタから実際に読み取っているのは、各引数が `CoreExpr::Closure { func, .. }` かどうか、および `!is_scalar_non_closure_expr(a)` かどうかの 2 情報だけである。

さらに、同解析は高階関数を経由した閉包伝播において `ret_closures` を `env_closures` および `flow_closures` へ合流させる（`:1993-2019`）。
その上で、`analyze_program_effects`（`:2046-2238`）は 3 本の全プログラム不動点ループ（`:2056-2074`、`:2101-2124`、`:2153-2178`）を回し、ループ反復ごとに `closure_ops_for_targets`（`:2038-2044`）と `uncaught_ops_in_expr`（`:2256-2365`）を呼び出している。
`uncaught_ops_in_expr` は AST ノードを 1 段降りるたびに新しい `BTreeSet<String>` をヒープ確保して文字列を複製している。

### 4. `.mcor` バイナリ形式と互換性

`crates/mimoid-ir/src/frontend_ir.rs:11-28` は `.mcor` バイナリのヘッダとして `MCORE_IR_SCHEMA_VERSION = 1` と `MCORE_IR_SCHEMA_VERSION_V2 = 2`、およびビットフラグ `MCORE_BIN_FLAG_*`（現在 bit 0 から bit 6 まで使用済み）を定義している。
`encode_expr`（`:3082-3361`）および `decode_expr`（`:3630-4510`）は、式のオペコードをタグ `0` から `32` まで割り当てており、`Perform` はタグ `19`（`:3251`、`:3827`）を使用している。

## 実装すること

### 1. `HostCall` バリアントの追加とフロントエンド分離

`FrontendExpr`（`crates/mimoid-ir/src/frontend_ir.rs`）および `CoreExpr`（`crates/mimoid-ir/src/mcore.rs`）に、ホスト呼び出し専用の `HostCall` バリアントを追加する。
`FrontendExpr::Perform` および `CoreExpr::Perform` は、代数的エフェクトの操作呼び出し（`Handle` によって捕捉される前提の操作）のみに限定する。

フロントエンドにおけるホスト呼び出し生成を次のように変更する。

- `languages/common/src/ir.rs` に `host_call(eff: Option<String>, op: impl Into<String>, args: Vec<FrontendExpr>) -> FrontendExpr` ヘルパーを追加する。
- `languages/common/src/ir.rs:401-413` の `rt_putstr`（およびこれを利用する `rt_println`）が `FrontendExpr::Perform` ではなく `host_call(None, "rt_putstr", vec![expr])` を返すように変更する。
- `languages/haskell/src/lower.rs:217-292` の 6 個の `OptionalEffect`（`rt_does_file_exist`、`rt_path_is_symlink`、`rt_file_size`、`rt_read_file_into`、`rt_hget_some_into`、`rt_hput_bytes`）を `perform(...)` から `host_call(...)` へ置き換える。
- 他言語フロントエンド（Koka、OCaml、Idris2、Scala3、Emet）において、`FrontendHostEffect` としてホスト呼び出しを表す箇所があれば同様に `host_call` へ揃える。

`crates/mimoid-ir/src/mcore.rs` の各走査関数（`collect_free_vars`、`map_expr_children`、`expr_node_count`、`simplify_core`、`inline_small_funcs`、および `infer_expr_purity`）に `CoreExpr::HostCall` の処理を追加する。
`infer_expr_purity` における `CoreExpr::HostCall` の既定純粋性は `Purity::MutOrHostEffect` とし、コンパイラ全体で `program.host_effects` を参照できる文脈では宣言側の `purity`（`ReadOnlyEffect` または `MutOrHostEffect`）を用いる。

`crates/mimoid-ir/src/mssa.rs:2939-2965` は `CoreExpr::HostCall { eff, op, args }` を `find_host_effect` で照合して `SsaInst::HostCall` へ変換する。
`CoreExpr::Perform` が `lower_algebraic_effects` の完了後に `mssa.rs` へ到達した場合は、従来どおり未捕捉の代数的エフェクトとして `LowerError` を返す。

### 2. `.mcor` ワイヤ形式の互換性と移行計画

`.mcor` バイナリ形式に後方互換性を保った拡張を施し、既存の `.mcor` ファイルが破壊されない移行経路を設ける。

- `crates/mimoid-ir/src/frontend_ir.rs` に新しい v2 フラグ `MCORE_BIN_FLAG_HOST_CALL_V2: u16 = 0x0080` を追加し、`MCORE_BIN_KNOWN_FLAGS_V2` に含める。
- `encode_expr` および `decode_expr` に式タグ `33` として `FrontendExpr::HostCall { eff, op, args }` を追加し、タグ `33` は `version >= 2` かつ `(flags & MCORE_BIN_FLAG_HOST_CALL_V2) != 0` の場合（または v2 デコード互換ルール下）に受理する。
- `FrontendCoreModule::effective_binary_header` は、モジュール内に `FrontendExpr::HostCall` が存在する場合に `MCORE_IR_SCHEMA_VERSION_V2` と `MCORE_BIN_FLAG_HOST_CALL_V2` を設定し、`HostCall` を含まないモジュールのヘッダフラグとバイト列は従来と不変とする。
- 旧バージョンの `.mcor` 読み込み互換のため、`lower_frontend_to_core`（`crates/mimoid-ir/src/frontend_ir.rs`）は、モジュール内に `FrontendExpr::Handle` が 1 件も存在しない場合、または `FrontendExpr::Perform` の `(eff, op)` が `module.host_effects` に一致して同モジュール内のどの `Handle` にも捕捉されない場合に、その `Perform` を `CoreExpr::HostCall` へ自動正規化する。
- 旧 `.mcor` との互換経路は次期メジャーまたは移行完了まで維持し、正規化によって既存の `.mcor` テストおよび外部生成済み `.mcor` 入力の動作を壊さない。

### 3. `program_has_effects` の判定修正

`crates/mimoid-ir/src/mcore.rs:1371` の `program_has_effects` を、`CoreExpr::Handle { .. }` の有無のみを判定するように変更する。

```rust
CoreExpr::Handle { .. } => return true,
```

`Handle` が 0 件のプログラムでは代数的エフェクトのハンドラが存在しないため、`lower_algebraic_effects` は即座にリターンする。
もし `Handle` が 0 件のプログラムに真の未捕捉 `CoreExpr::Perform` が誤って残っていた場合でも、従来の `analyze_program_effects` は `reachable` が空集合になるため `eff_ops` がすべて空になり、何も書き換えずに `mssa.rs` で未捕捉エラーを報告していた。
したがって `Handle` の有無のみを調べる変更は、`Handle = 0` の正常系（`HostCall` のみを含む Haskell プログラム等）からエフェクト解析コストを完全に除きつつ、未捕捉 `Perform` のエラー検出意味論も保存する。

### 4. `analyze_program_effects` の AST クローン撤廃と `BitSet` 化

`Handle` が存在するプログラム（Koka、Scala3、OCaml 等）のエフェクト解析を高速化するため、`collect_call_edges_for_closures` と `analyze_program_effects` を次のように書き換える。

- `collect_call_edges_for_closures`（`mcore.rs:1759-1854`）を書き換え、`(String, Vec<CoreExpr>)` の構築と `args.clone()` および `captures.clone()` を完全に廃止する。
- 走査時点で `fn_syms: &SymTable` を直接参照し、`ClosureCallEdge { cid: usize, direct_clos: Vec<usize>, has_opaque_arg: bool }` を AST のクローンなしでその場生成する。
- 操作名（`op: String`）ごとに `op_syms: SymTable` を一度だけ構築して `OpId(usize)` へ写像し、`can_perform`、`reachable`、および `eff_ops` の表現を `Vec<BTreeSet<String>>` から `Vec<BitSet>` へ置き換える。
- `uncaught_ops_in_expr`（`mcore.rs:2256-2365`）のノード毎の `BTreeSet<String>` 新規確保を廃止し、関数ごとに確保した単一の `&mut BitSet` アキュムレータへ書き込む再帰走査（`Handle` の局所除外のみ一時 `BitSet` を再利用）へ変更する。
- `collect_handle_reachability`（`mcore.rs:2368`）と `propagate_reachability_in_expr`（`mcore.rs:2111`）も同様に `BitSet` および `OpId` ベースの操作へ置き換え、文字列比較と集合クローンを除去する。

## 実装しないこと

- 代数的エフェクトの意味論変更、ハンドラの最適化手法（tail-resumptive 証拠渡しや bounce CPS 変換）自体の再設計は行わない。
- `CoreExpr` 全体の識別子 `String` から `SymId` への全面移行や `mcore.rs` のモジュール分割は本 ADR の対象外とし、後続のモジュール分割 ADR（`ADR 0150` 予定）へ委ねる。
- 例外解析（`Throw` / `TryCatch` の `may_throw` 解析）や `purity` 推論の精度向上は別 ADR（`ADR 0147` 予定）で扱う。
- サンク表現やアダプタ生成の削減は `ADR 0145` で扱う。

## 型とデータ構造

`crates/mimoid-ir/src/frontend_ir.rs` および `crates/mimoid-ir/src/mcore.rs` に追加する AST バリアントと、バイナリフラグおよび解析データ構造の型は次のとおりである。

```rust
// crates/mimoid-ir/src/frontend_ir.rs
pub const MCORE_BIN_FLAG_HOST_CALL_V2: u16 = 0x0080;

pub enum FrontendExpr {
    // ... 既存バリアント ...
    HostCall {
        eff: Option<String>,
        op: String,
        args: Vec<FrontendExpr>,
    },
    Perform {
        eff: Option<String>,
        op: String,
        args: Vec<FrontendExpr>,
    },
    // ...
}

// crates/mimoid-ir/src/mcore.rs
pub enum CoreExpr {
    // ... 既存バリアント ...
    HostCall {
        eff: Option<String>,
        op: String,
        args: Vec<CoreExpr>,
    },
    Perform {
        eff: Option<String>,
        op: String,
        args: Vec<CoreExpr>,
    },
    // ...
}
```

`analyze_program_effects` 内のエフェクト集合は文字列の `BTreeSet` から `SymTable` と `BitSet` の組へ移行する。

```rust
// crates/mimoid-ir/src/mcore.rs (analyze_program_effects 内部状態)
struct EffectSetTable {
    op_syms: SymTable,
    can_perform: Vec<BitSet>, // fid -> BitSet<OpId>
    reachable: Vec<BitSet>,   // fid -> BitSet<OpId>
    eff_ops: Vec<BitSet>,     // fid -> BitSet<OpId>
}
```

## 不変条件

- `I1`: `FrontendExpr::HostCall` および `CoreExpr::HostCall` は代数的エフェクトの `Handle` によって捕捉されず、`program_has_effects` は `HostCall` の有無にかかわらず `CoreExpr::Handle` が 0 件なら必ず `false` を返す。
- `I2`: `HostCall` は `mssa.rs` で `find_host_effect` を通じて `SsaInst::HostCall` へ変換され、`Handle` が 0 件のプログラムでも実行時 I/O（`rt_putstr` 等）の振る舞いは変更前と同一である。
- `I3`: `Handle` を含むプログラムでは、新しい `BitSet` ベースの `analyze_program_effects` が算出する `eff_ops`、`tail_resumptive_funcs`、`bounce_funcs`、`evidence_slots`、および `op_to_slot` は、従来の `BTreeSet<String>` ベース実装と集合内容が一致する。
- `I4`: `.mcor` の `to_binary_bytes` と `from_binary_bytes` のラウンドトリップは `FrontendExpr::HostCall` を保持し、`HostCall` を含まないモジュールのバイナリエンコードは既存の v1/v2 仕様と同一のフラグで出力される。
- `I5`: 旧フォーマットの `.mcor` バイナリに含まれる未捕捉の `FrontendExpr::Perform`（`host_effects` に宣言があり `Handle` がない場合）は、`lower_frontend_to_core` を通じて正しく `CoreExpr::HostCall` として受理および実行される。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Handle` 0 件かつ `HostCall` 0 件の純粋プログラム | `program_has_effects` が `false` を返し、`lower_algebraic_effects` を実行しない | I1 |
| `Handle` 0 件かつ `HostCall`（`rt_putstr`）1 件以上を含む Haskell プログラム | `program_has_effects` が `false` を返し、`SsaInst::HostCall` へ変換されて出力が一致する | I1, I2 |
| `Handle` 0 件で未定義の `Perform` を含む不正プログラム | `lower_algebraic_effects` を通過後に `mssa.rs` が未捕捉エフェクトエラーを返す | I1 |
| `Handle`（`TailResumptive` および `GeneralCont`）と `HostCall` が混在する Koka プログラム | `HostCall` は捕捉対象にならず、`Perform` のみが従来と同一の `eff_ops` とハンドラ変換を受ける | I1, I3 |
| 高階関数およびクロージャ経由で複数 `op` を呼ぶ `Handle` 付きプログラム | `collect_call_edges_for_closures` と `BitSet` 不動点が従来と同一の `bounce_funcs` を計算する | I3 |
| `HostCall` を含む `FrontendCoreModule` の `.mcor` シリアライズと再読み込み | `MCORE_BIN_FLAG_HOST_CALL_V2` が付与され、再読み込み後に `HostCall` が復元される | I4 |
| `HostCall` を含まない `FrontendCoreModule` の `.mcor` シリアライズ | `MCORE_BIN_FLAG_HOST_CALL_V2` が立たず、既存スキーマフラグのまま出力される | I4 |
| タグ `19`（旧 `Perform`）の `rt_putstr` を持つレガシー `.mcor` バイト列 | デコード後の lowering で `CoreExpr::HostCall` に正規化され、正常にコンパイルおよび実行できる | I5 |

## 受けいれ条件

- `A1`: `FrontendExpr::HostCall`、`CoreExpr::HostCall`、`MCORE_BIN_FLAG_HOST_CALL_V2`、および `program_has_effects` の `Handle` のみ判定が実装され、`languages/haskell/src/lower.rs` と `languages/common/src/ir.rs` のホスト I/O が `HostCall` を生成する。
- `A2`: `collect_call_edges_for_closures` から `Vec<CoreExpr>` クローンが除去され、`analyze_program_effects` および `uncaught_ops_in_expr` が `SymTable` と `BitSet` を使用する実装に置き換わる。
- `A3`: `I1` から `I5` を検証する単体テストおよび結合テスト（`adr0144_i*` 命名規約）がすべて通過し、`cargo test --workspace`（または対象クレート全テスト）、`cargo fmt --check`、および `cargo clippy --all-targets -- -D warnings` が通過する。
- `A4`: 【推定効果の実測検証】`peghs_direct` の `nat_opt` および `nat_noopt` コンパイルを再計測し、`lower_algebraic_effects_us` が現状の `13.69s`（`77.3%`）および `37.45s`（`62.2%`）から `< 1 ms` に短縮されること、ならびに `Handle` を含むベンチマーク（Koka 等）で `analyze_program_effects` の時間が悪化せず改善することを確認して `docs/benchmarks/` に記録する。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0144_i<番号>_` または `adr0144_a<番号>_` で始める。
IR および解析テストは `crates/mimoid-ir/tests/adr0144.rs` に、Haskell フロントエンドテストは `languages/haskell/tests/adr0144.rs` に配置する。

1. `adr0144_i1_program_has_effects_ignores_host_call_without_handle`: `CoreExpr::HostCall` のみを含む `CoreProgram` に対して `program_has_effects` が `false` を返し、`CoreExpr::Handle` を含む場合のみ `true` を返すことを検証する。
2. `adr0144_i1_i2_haskell_host_io_emits_host_call_and_runs`: `putStrLn` や `doesFileExist` を含む Haskell プログラムを lower したとき `FrontendExpr::HostCall` が生成されて `Perform` と `Handle` が 0 件であり、ネイティブまたは Wasm 実行で期待出力が得られることを検証する。
3. `adr0144_i3_bitset_effect_analysis_matches_legacy_for_higher_order_handles`: 高階クロージャ経由の `TailResumptive` および `GeneralCont` ハンドラと `HostCall` を混在させた `CoreProgram` において、`analyze_program_effects` が正しい `eff_ops`、`bounce_funcs`、`evidence_slots`、および実行結果を生成することを検証する。
4. `adr0144_i4_mcor_roundtrip_preserves_host_call_and_flags`: `HostCall` ありのモジュールでは `MCORE_BIN_FLAG_HOST_CALL_V2` が設定されて `.mcor` ラウンドトリップで `HostCall` が保持され、`HostCall` なしのモジュールでは当該フラグが立たないことを検証する。
5. `adr0144_i5_legacy_perform_host_effect_migrates_to_host_call`: タグ `19` の `FrontendExpr::Perform` で `rt_putstr` を持つ旧形式バイナリを読み込んだとき、`Handle` がなければ `CoreExpr::HostCall` に正規化されて `program_has_effects` が `false` となり、正常にコンパイルおよび実行できることを検証する。
6. 手動計測（`A4`）: 実装後に `peghs_direct`（`nat_opt`、`nat_noopt`）および Koka の `Handle` ありプログラムをプロファイル付きでコンパイルし、`lower_algebraic_effects_us` の数値と実行結果のパリティを確認する。

## トレードオフ

### 利点

- `Handle` が存在しないプログラム（Haskell 全体を含む）において、`lower_algebraic_effects` のコストが完全に消滅し、実測された `peghs_direct` `nat_opt` の `77.3%`（`13.69s`）および `nat_noopt` の `62.2%`（`37.45s`）のコンパイル時間削減が見込まれる（数値は現状計測に基づく推定）。
- `Handle` を持つプログラムでも AST クローンとノード毎 `BTreeSet<String>` 確保がなくなるため、解析のメモリ使用量と時間が削減される（`< 10 ms` 級への短縮を見込むが、実測は `A4` で確定する）。
- ホスト I/O と代数的エフェクトの概念境界が IR 型の上で明確になり、将来の最適化パスがホスト呼び出しを誤ってエフェクト扱いする余地がなくなる。

### リスクと緩和策

- `FrontendExpr` と `CoreExpr` の双方で全マッチ箇所に `HostCall` を追加する必要があるため変更箇所が多いが、Rust コンパイラの網羅性検査により見落としを静的に検出し、既存の `Perform` テストと `A3` で検証する。
- `FrontendExpr::Perform` をホスト呼び出しにも使っていた外部生成済み `.mcor` ファイルについては、`I5` の自動正規化（`Handle` 不在かつ `host_effects` 一致時に `HostCall` へ変換）により後方互換性を維持する。
- 旧形式との両立期間中は `Perform` がホスト効果にフォールバックする経路が `mssa.rs` ではなく `frontend_ir.rs` に残るため、フロントエンド移行がすべて完了した段階で将来の ADR により廃止する判断が必要になる。

## 参考文献

- [IR、最適化、ランタイム、アーキテクチャおよびホットスポット監査（2026-12-19）](../research/2026-12-19-ir-architecture-and-hotspot-audit.md)
- `tett23/mimoid` コミット `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`: `crates/mimoid-ir/src/{frontend_ir.rs,mcore.rs,mssa.rs}`、`languages/common/src/ir.rs`、`languages/haskell/src/lower.rs`
- `tett23/peg-hs` コミット `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`: `PegHsEntryDirect.hs`
- `dotfiles ADR 0124`（不変条件、受けいれ条件、およびテスト名の規則）
