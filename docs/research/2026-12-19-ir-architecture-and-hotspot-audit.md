# IR、最適化、ランタイム、アーキテクチャおよびホットスポット監査（2026-12-19）

## 概要

本調査は、[ADR 0141](../adr/0141-update-peg-hs-head-4ced2f0.md)、[ADR 0142](../adr/0142-prelude-scanl-and-overloaded-strings-patterns.md)、および [ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) の統合直後（`1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）において、`mimoid` の IR 設計、最適化パイプライン、ランタイム、および実行時ホットスポットに構造的な破綻や無駄な処理がないかを監査した記録である。
`tier3` によるプロファイラ計測および IR ダンプ採取、`tier2` による一次切り分け、および `tier1`（`Gemini 4 Carbon`）による深掘り監査の結果、単なる局所的な最適化漏れにとどまらない複数の構造的欠陥が確認された。

最も深刻な発見は 4 点ある。
第一に、`HostCall`（ホスト I/O）を代数的エフェクトの `Perform` として発行しているために、`Handle` が 0 件の Haskell プログラムでも `lower_algebraic_effects` が `peghs_direct` のネイティブ最適化コンパイル時間の `77.3%`（`13.69s / 17.70s`）を占めている `[P1][P4]`。
第二に、最適化の有効化によってコードサイズ、サンク数、および参照カウント命令がむしろ増大している（`micro.hs` で Wasm `+16%`、ネイティブ `+20%`、`peghs_direct` で `LetRec +69%`、`Force +40%`、`Drop +33%`）`[P1][P4]`。
第三に、実行時プロファイルの leaf サンプルの `62.71%`（`peghs_direct`）から `77.47%`（`micro`）が `__mimoid_drop`、`__mimoid_alloc_uninit`、`_mimoid_force`、`__mimoid_dup`、`_mimoid_free_cell`、`_mimoid_dispatch`、`_mimoid_apply1` などの純粋なランタイム処理で占められており、`DropReuse`（`0` / `42`）と `local_allocs`（`4` / `22`）がほぼ機能していない `[P1][P4]`。
第四に、Haskell フロントエンドの `_hcon` `LetRec` 偽装、`let_strict` の `MutOrHostEffect` 汚染、二重セルサンク、`result_traced` 無視、グローバル `has_exceptions`（`CondBr` の `83.4%` が `ExcCheck`）、および全関数アダプタ生成（`24,931` シンボル）が互いに増幅し合い、IR の表現境界とフェーズ順序が崩れている `[P1][P2]`。

一方で、各 P0〜P2 改修の最終的な削減幅、`micro` で `tail_calls_emitted` が `519 → 290` に減った個別原因、`peghs_direct_opt.wasm` の最大関数 `index=6664`（`547,436 B`）の生成要因、および `x86_64.rs` の非インライン RC 詳細などは未確認として分離している。
なお、ADR 違反および予算違反の正式監査は別文書 [2026-12-19-conformance-audit.md](../audits/2026-12-19-conformance-audit.md) に記録した `[P5]`。

## 対象の関係とパイプライン

現行パイプライン（実線、観測済み）と、再設計案（破線、設計提案）の境界を以下に示す。
実線はソースコードと実測ログで確認した経路、破線は未実装の統合または分割の提案である。

```mermaid
flowchart TD
    subgraph Observed["現行パイプライン（観測済み: 1fafeaa）"]
        FE1["Frontend (Haskell 等)\n_hcon LetRec 偽装 / let_strict 汚染\nHostCall を Perform で発行"] --> MC1["mCore (12,838 行 / 33 vars)\nlower_algebraic_effects が 77.3%\nbounded なし inline / dead LetThunk 残置"]
        MC1 --> MS1["mSSA (10,946 行 / 48 vars)\ninsert_shared_dups → reuse → infer_types\n→ uniform_boxing → perceus_rc\n(順序逆転 / liveness 3 重 / 2 重解析)"]
        MS1 --> CFG1["compact_cfg (全解析の後)"]
        CFG1 --> BE1["Native / Wasm\n二重セル thunk / result_traced 無視\n全関数アダプタ 24,931 個 / 非 inline RC"]
    end

    subgraph Proposed["提案パイプライン（未実装・設計提案）"]
        FE2["Frontend -> .mcor\nHostCall と Perform を分離"] -.-> MC2["mCore (SymId 化・パス分割)\ndemand/strictify / 予算付き inline\neffects は Handle 有のみ"]
        MC2 -.-> HL["HLIR (型付き SSA)\nCFG 圧縮 → 型/closed ctor\n→ 例外 may_throw → 単一所有権・再利用"]
        HL -.-> LL["LLIR (低レベル SSA)\nタグ付き即値 / 単一セル thunk\n→ Perceus RC → 局所確保"]
        LL -.-> BE2["Native / Wasm\ninline RC fast-path\nエスケープ関数のみアダプタ"]
    end
```

## 範囲と方法

対象リポジトリは `tett23/mimoid`（`HEAD = 1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）であり、関連ワークロードとしてローカルキャッシュの `tett23/peg-hs`（`4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`）の `PegHsEntryDirect.hs` と自作 Haskell マイクロスイート `micro.hs`（再帰、正格および遅延レコード、リスト、`Text`、クロージャ）を用いた `[P4]`。
コード変更は一切行わず、すべて読み取り専用で実施した。
監査のスクラッチ出力および生ログは `/tmp/mimoid-audit-2026-12-19/` に保存している `[P4]`。

| クレートまたはディレクトリ | Rust 行数 | 主な巨大ファイル（行数） |
| --- | ---: | --- |
| `crates/mimoid-ir/src/` | 31,084 | `mcore.rs` (12,838), `mssa.rs` (10,946), `frontend_ir.rs` (4,687) |
| `crates/mimoid-wasm/src/` | 11,306 | `wasm.rs` (8,953), `wasm_embed.rs` (2,049) |
| `crates/mimoid-native/src/` | 24,441 | `x86_64.rs` (7,637), `aarch64.rs` (7,400), `lib.rs` (1,830), `linker/input.rs` (1,511) |
| `src/` | 6,590 | `emet/lower.rs` (1,896), `main.rs` (985), `emet/ast.rs` (906), `help.rs` (898) |
| `languages/*/src/`（サブディレクトリ含む総計） | 201,302 | `emet/` (132,299), `idris2/` (12,366), `haskell/` (12,053), `koka/` (10,913), `scala3/` (9,985), `ocaml/` (8,448), `fsharp/` (5,892), `common/` (5,346) |

IR の主要な型定義と variant 数は、`FrontendExpr`（`crates/mimoid-ir/src/frontend_ir.rs:120-237`）が 33、`CoreExpr`（`crates/mimoid-ir/src/mcore.rs:108-225`）が 33、`SsaInst`（`crates/mimoid-ir/src/mssa.rs:110-357`）が 48 である `[P1]`。
`.clone()` 出現数上位は、`mcore.rs`（285）、`languages/haskell/src/infer.rs`（279）、`mssa.rs`（170）、`src/emet/lower.rs`（135）、`languages/haskell/src/lower.rs`（110）であった。
`crates/mimoid-ir/src/` 内で 500 行を超える単一関数は `vectorize_loops_ssa`（`mssa.rs:10005-10815`、811 行）である。

## プロファイラおよび IR 計測結果

### ビルドおよびコンパイル時間

リリースビルドは `mimoid` が `45.66s` real（`146.52s` user、`ru_maxrss 703,365,120 B`）、`mimoid-hs`（`libpeghs 4ced2f0`）が `36.84s` real（`154.49s` user、`ru_maxrss 661,618,688 B`）であった `[P4]`。
各ワークロードのコンパイル時間と出力サイズは次のとおりである（すべて終了コード `0`、`n = 1`）。

| ワークロード | コマンド種別 | モード | real (s) | user (s) | 出力サイズ (B) | 生ログ |
| --- | --- | --- | ---: | ---: | ---: | --- |
| `micro.hs` | `mimoid-hs --emit mcor` | opt | 18.81 | 4.25 | 226,184 | `micro/` |
| `micro.mcor` | `mimoid compile --target wasm32-unknown-unknown` | `--no-opt` | 4.06 | - | 2,818,612 | `micro/` |
| `micro.mcor` | `mimoid compile --target wasm32-unknown-unknown` | opt | 5.80 | - | 3,273,288 | `micro/` |
| `micro.mcor` | `mimoid compile --target aarch64-apple-darwin --emit exe` | `--no-opt` | 6.70 | - | 3,583,559 | `micro/` |
| `micro.mcor` | `mimoid compile --target aarch64-apple-darwin --emit exe` | opt | 8.25 | - | 4,310,087 | `micro/` |
| `PegHsEntryDirect.hs` | `mimoid-hs --emit mcor` | opt | 52.31 | 51.75 | 2,718,315 | `peghs/` |
| `peghs_direct.mcor` | `mimoid compile --target aarch64-apple-darwin --emit staticlib` | `--no-opt` | 60.80 | 24.25 | 30,974,952 | `peghs/` |
| `peghs_direct.mcor` | `mimoid compile --target aarch64-apple-darwin --emit staticlib` | opt | 17.94 | 16.60 | 32,243,352 | `peghs/` |
| `peghs_direct.mcor` | `mimoid compile --target wasm32-unknown-unknown` | `--no-opt` | 31.06 | 21.30 | 20,271,532 | `peghs/` |
| `peghs_direct.mcor` | `mimoid compile --target wasm32-unknown-unknown` | opt | 141.82 | 31.53 | 18,675,306 | `peghs/` |

`peghs_direct` の `nat_opt`（`total_us = 17,703,089`）における主要フェーズ内訳は、`lower_algebraic_effects_us = 13,689,293`（`77.3%`）、`infer_vreg_types_us = 745,189`、`simplify_core_us = 504,026`、`backend_codegen_us = 493,336`、`ssa_lower_func_us = 336,977`、`cse_ssa_us = 286,648`、`analyze_uniqueness_us = 234,273`、`analyze_local_allocs_us = 163,448`、`ir_dumps_us = 156,203` であった `[P4]`。
`nat_noopt` でも `lower_algebraic_effects_us = 37,451,925 / 60,216,877`（`62.2%`）を占め、`wasm_opt` では `129,912,370 us`（`real 141.82s / user 31.53s` であり、`profiler.rs:22` が `Instant::now()` の wall clock を使うためホスト負荷やスリープの膨張が混入している）であった `[P1][P4]`。
また `libpeghs_direct_opt.a`（`text = 24,646,416 B`、`50,685` シンボル）の内訳は、`runtime_or_entry = 18,355` シンボル / `15,844,660 B`、`adapter = 24,931` シンボル / `1,366,480 B`、`user = 7,397` シンボル / `7,413,008 B` であった。

### 最適化前後の IR 規模比較

| 指標 | `micro` no-opt | `micro` opt | `peghs_direct` no-opt | `peghs_direct` opt |
| --- | ---: | ---: | ---: | ---: |
| `mCore` バイト数 | 1,484,444 | 1,693,400 | 13,365,592 | 15,861,890 |
| `mCore` `LetThunk` | 1,279 | 1,755 | 11,680 | 13,441 |
| `mCore` `LetRec` | 1,004 | 1,192 | 8,879 | 15,023 |
| `mCore` `Force` | 4,627 | 6,649 | 24,390 | 34,225 |
| `mSSA` 関数数 / ブロック数 / 命令数 | 3,648 / 20,012 / 88,515 | 4,781 / 26,804 / 104,333 | 23,587 / 111,553 / 814,802 | 25,721 / 136,686 / 647,135 |
| `mSSA` `Force` | 4,131 | 5,739 | 22,837 | 31,700 |
| `mSSA` `Dup` / `Drop` | 3,615 / 16,053 | 4,728 / 21,209 | 133,374 / 86,453 | 137,298 / 114,822 |
| `mSSA` `DropReuse` | 0 | 0 | 72 | 42 |
| `mSSA` `AllocCon` / `AllocThunk` | 10,244 / 1,758 | 10,713 / 2,443 | 59,228 / 15,339 | 51,157 / 18,322 |
| `mSSA` `BoxInt` / `UnboxInt` | 15,797 / 706 | 18,301 / 1,167 | 89,815 / 830 | 89,508 / 1,067 |
| `mSSA` `MakeClosure` / `ExcCheck` | - | - | - | 32,819 / 45,060 |
| `mSSA` `local_allocs` / `rc_scalar_skipped` | - | 4 / - | - | 22 / 0 |
| `mSSA` `unknown_vregs` / `scalar` / `heap_ptr` | - | - | - | 295,182 / 150,533 / 112,502 |

`peghs_direct` の `nat_opt` において、`unknown_vregs` は全 `558,217` VReg の `52.9%` を占め、`ExcCheck`（`45,060`）は `CondBr`（`54,019`）の `83.4%` に達している `[P4]`。
また `micro` では `tail_calls_emitted` が `519 → 290` に低下し、Wasm（`+16%`）およびネイティブバイナリ（`+20%`）のいずれも肥大化した。

### 実行時ホットスポット（`/usr/bin/time -l` および `/usr/bin/sample` 5s @ 1ms）

| ワークロード | real (s) | user (s) | sys (s) | `ru_maxrss` (B) | peak footprint (B) | instructions retired |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `micro_sample` (`buildTree 9`, `loopBench 16000`) | 8.98 | 7.66 | 0.16 | 2,523,136 | 1,343,872 | 110,521,030,757 |
| `bench_direct_opt` `20KB parse 1` | 80.61 | 16.62 | 0.71 | 742,948,864 | 822,526,960 | 111,419,898,539 |
| `bench_direct_opt` `20KB direct 1` | 77.19 | 20.08 | 0.78 | 482,492,416 | 470,680,296 | 143,522,898,744 |
| `bench_direct_opt` `20KB parse 3` | 131.64 | 36.99 | 1.76 | 1,588,183,040 | 1,578,583,576 | 223,248,641,843 |

`/usr/bin/sample` における leaf/self 上位ランタイム記号は次のとおりである（`peghs_direct` は総 `7,436` サンプルのうち待機スレッド `__ulock_wait` の `3,718` を除いたアクティブワーカ `3,718` サンプル比）`[P4]`。

| 順位 | `micro_sample`（4,023 samples） | 件数 (比率) | `peghs_direct parse 3`（3,718 active samples） | 件数 (比率) |
| ---: | --- | ---: | --- | ---: |
| 1 | `__mimoid_drop` | 1,061 (26.37%) | `__mimoid_drop` | 757 (20.36%) |
| 2 | `_mimoid_free_cell` | 589 (14.64%) | `__mimoid_alloc_uninit` | 425 (11.43%) |
| 3 | `__mimoid_alloc_uninit` | 531 (13.20%) | `_mimoid_force` | 367 (9.87%) |
| 4 | `_mimoid_force` | 491 (12.20%) | `__mimoid_dup` | 299 (8.04%) |
| 5 | `<deduplicated_symbol>` | 311 (7.73%) | `_mimoid_free_cell` | 286 (7.69%) |
| 6 | `__mimoid_dup` | 246 (6.11%) | `<deduplicated_symbol>` | 242 (6.51%) |
| 7 | `buildTree__direct` | 106 (2.63%) | `_mimoid_dispatch` | 157 (4.22%) |
| 8 | `_mimoid_dispatch` | 103 (2.56%) | `_hs_io_readref` | 132 (3.55%) |
| 9 | `_mimoid_apply1` | 96 (2.39%) | `Peg__Runtime__Internal__evalBody_` | 110 (2.96%) |
| 10 | `sumTree__direct` | 60 (1.49%) | `Peg__Runtime__Internal__lam5415` | 52 (1.40%) |

`<deduplicated_symbol>` を除いても、純粋なランタイム記号の self 合計は `micro_sample` で **`77.47%`**、`peghs_direct parse 3` で **`62.71%`** に達している。
なお `malloc`、`calloc`、`free`、および reuse 系記号のサンプルはいずれも `0` であった。

## 構造的な破綻と最適化漏れの詳細

### 1. `HostCall` と代数的エフェクトの混同（コンパイル時間 77.3% 支配）

`languages/haskell/src/lower.rs:217-292,1469` は `rt_does_file_exist` や `rt_putstr` などのホスト I/O を `FrontendExpr::Perform` として発行している `[P1]`。
`crates/mimoid-ir/src/mcore.rs:1371` の `program_has_effects` は `Perform | Handle` のいずれかが 1 件でもあれば `true` を返すため、`Handle` が 0 件（`tail_resumptive_handlers = 0`, `general_cont_handlers = 0`）でも `mcore.rs:1463` が全関数に対して `analyze_program_effects` を走らせる `[P1][P4]`。
同解析内の `collect_call_edges_for_closures`（`mcore.rs:1764-1775`）は全 `App`/`Closure` の引数 AST（`Vec<CoreExpr>`）をクローンし、`mcore.rs:1993-2019` が `ret_closures` を `env_closures`/`flow_closures` へ合流させるため高階関数だらけの Haskell IR で密な `BitSet` に飽和する。
続く 3 本の全プログラム不動点ループ（`mcore.rs:2056-2074,2101-2124,2153-2178`）が毎回 `closure_ops_for_targets` と `uncaught_ops_in_expr`（ノード毎に新規 `BTreeSet<String>` 確保、`mcore.rs:2256-2365`）を回すことで、`nat_opt` で `13.69s`、`nat_noopt` で `37.45s` を費やしている `[P1][P4]`。

### 2. Haskell フロントエンドの回避策と `purity` 汚染による最適化破壊

`languages/haskell/src/lower.rs:883-900` は「バックエンドの reuse が sharing を数えない」ための回避策として、フィールドを持つすべての `MakeCon` を `LetRec { bindings: [_hcon = MakeCon(...)], body: Var("_hcon") }` で包んでいる `[P1]`。
`peghs_direct` `nat_opt.err` には `_hcon` が `26,116` 箇所存在し、`simplify_core`（`mcore.rs:9482-9502`）が `LetRec` の伝播と DCE を一切行わないことと組み合わさり、`Case`-of-known-`MakeCon` および `contains_matching_alloc`（`mssa.rs:2411-2428`）を広範囲に阻害している `[P1][P4]`。

さらに `languages/haskell/src/lower.rs:3780-3787` の `let_strict` はすべて `purity: Some(Purity::MutOrHostEffect)` を刻印する `[P1]`。
`mcore.rs:9445` がこの値を保持するため、純粋関数の DCE（`mcore.rs:9450`）が止まり、さらに `mssa.rs:2704` で `purity != TotalPure` と判定されて不要な `ExcCheck` が増える。
[ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) の結果 `delay_strict`（`lower.rs:1765-1778`）は `is_atomic(&e) && !matches!(e, E::Var(_))` の条件で既知 WHNF の `Var` にも `Let { purity: MutOrHostEffect, value: Force(Var) }` を生成するため、この汚染がさらに拡大する構造にある `[P1]`。

### 3. `mCore` パス群の欠陥と順序破綻

| 対象と箇所 | 確認した欠陥 | 実測または影響 |
| --- | --- | --- |
| `inline_small_funcs`（`mcore.rs:1095-1116,7804-7953`） | call-site 上限、caller サイズ上限、コード膨張予算がいずれも存在しない（32/128/256 ノード）。4 周回し各周で比較用に `func.body.clone()` を実施（`:1100`）。 | `micro` で Wasm `+16%`、native `+20%`、`inlined_calls=991`。`peghs_direct` で `inlined_calls=21,226`、`LetRec +69%`、`Force +40%`。 |
| `sink_conditional_thunks`（`mcore.rs:995-1007,8054-8285`） | インライン前に 1 回のみ実行。`Let` 経由ごとに `value.clone()`（`:8229`）。`LetThunk`/`LetRec`/`Join` 越しの sink 不可。 | `micro`: `thunks_sunk=0`、`peghs_direct`: `thunks_sunk=3`。 |
| `strictify_thunks`（`mcore.rs:8287-8331`） | `CycleMode::StrictCycleError` のみ対象（`:8298`）で `CycleMode::Blackhole` を全無視。需要解析不在。`unforce_var`（`:8323-8331`）が変数シャドーイングを無視する不具合あり。 | `micro` / `peghs_direct` とも `thunks_strictified=0`。 |
| `simplify_core`（`mcore.rs:9463-9502,9692-9703`） | 未使用 `LetThunk` / `LetRec` を削除しない。`LetThunk` で `without_linear()`。`Force(Var)` は `ctors`/`closures` のみ判定し `Force(Force)` や `Force(Prim)` を畳めない。 | `peghs_direct` で `Force` `34,225` 件が残存。 |
| `specialize_typeclasses`（`mcore.rs:1227-1273`） | `name.split('$')` 3 分割で `{cname}__spec_Int` を生成する仮実装（`:1256`）。`func.body.clone()` を 2 回実施（`:1265-1266`）。 | `micro` / `peghs_direct` とも `dicts_eliminated=0`。 |
| `break_cyclic_closure_letrecs`（`mssa.rs:2021-2034`） | `CoreProgram` 書き換えにもかかわらず `mssa.rs` に混入。変更なしでも `func_map` と `f_cloned` で全関数を二重クローン（偽の `Cow`）。 | コンパイル時間・メモリ浪費。 |

### 4. `mSSA` のフェーズ順序破綻と重複解析

現在の `mssa.rs:609-629` および `src/lib.rs:419-453` は、依存関係の向きが逆転している `[P1]`。

1. `insert_shared_dups`（`mssa.rs:611`）が型推論および `propagate_owned_params`（`:8954`）より前に `Dup` を挿入し、独自 liveness（`:2324-2345`）と `consumed` 不動点（`:2269-2320`）を持つ。
2. `analyze_uniqueness_and_branchless_reuse`（`mssa.rs:616`）は `insert_shared_dups` の入れた `Dup` で一意性を失い（`:9291`）、`step_uniqueness_inst`（`:9264-9314`）は `AllocCon`/`AllocReuse`/`Copy` 以外で一意性をすべて破棄する。さらに `is_scrutinee_reused`（`:1244-1262`）は `field_from` 由来を無条件に抑止（`:1253`）するため、`reuse_allocs` は `micro=0`、`peghs_direct=42`（`no-opt=72` から悪化）にとどまる。
3. `infer_vreg_types`（`mssa.rs:620`）は `analyze_closed_ctor_fields_per_fn`（`:6445`）を呼び、`stats.rc_scalar_skipped`（`:6633-6636`）を `insert_perceus_rc` 実行前に集計するため常に `0` を記録する。
4. `insert_uniform_boxing`（`mssa.rs:621`）が `analyze_closed_ctor_fields_per_fn` を 2 回目実行（`:7235`）し、`lower_func` の集めた `_alloc_ctor_fields`（`:7232`）を捨てている。`ValType::Unknown` 境界で整数がヒープ確保の `BoxInt` に変換されるため、`peghs_direct` で `BoxInt=89,508` 対 `UnboxInt=1,067`（`83.9:1`）、`micro` で `18,301` 対 `1,167`（`15.7:1`）となっている `[P4]`。
5. `insert_perceus_rc`（`mssa.rs:623`）は `is_rc_managed_type`（`:8186-8191`）が `Unknown` を含むため、`peghs_direct` の `295,182 / 558,217`（`52.9%`）の `Unknown` VReg にすべて `Dup`/`Drop` を発行する。`propagate_owned_params`（`:8954-9075`）は 2 本目の所有権不動点であり、`compute_liveness`（`:9224-9262`）が `Vec<BTreeSet<VReg>>` と命令毎の `live_after_inst: Vec<BTreeSet<VReg>>`（`:8600-8606`）を確保する。
6. `analyze_local_allocs` は `mssa::lower_to_ssa`（`mssa.rs:425`）と `compile_core_program_with_profile`（`src/lib.rs:446`）で `lower_trampolines` との順序が食い違い、`compute_escaped_vregs_into`（`mssa.rs:9653-9678`）は `*target <= bb.id` および `AllocThunk`（`:9732`）でほぼ全確保を逃避扱いするため、`local_allocs` は `micro=4`、`peghs_direct=22` しかない。
7. `compact_cfg`（`src/lib.rs:379`）が全 `mSSA` 解析の完了後にしか走らない。

また、liveness 実装が `mssa.rs:2324-2345`、`mssa.rs:9224-9262`（`BTreeSet`）、および `crates/mimoid-native/src/lib.rs:301-319`（`BitSet`）の 3 箇所に重複している `[P1]`。
さらに `vectorize_loops_ssa`（`mssa.rs:10005-10055`）は固定の `bb0 -> bb1` 構造に依存し、`peghs_direct` では `15 us` 空振りしていた。

### 5. グローバル `has_exceptions`、二重セルサンク、`result_traced` 無視、過剰アダプタ

- **グローバル `has_exceptions`**（`mssa.rs:528`）: プログラム全体に 1 箇所でも `Throw`（`peghs_direct` では stdlib 等に 649 件、`TryCatch` 1 件）があれば、全非 `TotalPure` `Call`（`:2704`）、全 `ApplyClosure`（`:2749`）、全 `Force`（`:2521`）の後に `ExcCheck` + `CondBr` + 2 ブロック（`:3062-3090`）が挿入される。`peghs_direct` では `ExcCheck = 45,060` が `CondBr = 54,019` の `83.4%` を占める `[P4]`。
- **二重セルサンクと不滅リーク**（`mssa.rs:1501-1595`）: 非 WHNF `Blackhole` サンクごとに、ダミー引数 `__thunk_unit` 付きの `MakeClosure`（`__mimoid_thunk_N`）と `AllocThunk`（32 B）の 2 回確保と 2 回解放を行う。循環サンク（`:1573-1591`）は `MakeImmortal` により永久に解放されない。
- **`result_traced` 無視と無条件 `__mimoid_dup`**: `crates/mimoid-native/src/aarch64.rs:6222,6239-6240`、`x86_64.rs:6459,6477-6478`、および `crates/mimoid-wasm/src/wasm.rs:7255,7299-7300` が `result_traced: _` を捨て、`eval_mask = 2` をハードコードしている。そのため `aarch64.rs:2396-2407` と `wasm.rs:2589-2607` は評価済みサンクの force 毎に（スカラー結果であっても）必ず `__mimoid_dup` を呼ぶ `[P1]`。
- **全関数アダプタ生成とジャンプテーブル**: `crates/mimoid-native/src/lib.rs:880-886` と `crates/mimoid-wasm/src/wasm.rs:457-463` が、間接呼出の有無に関わらず `!params.is_empty()` の全関数に `__mimoid_adapter_N` を生成する（`peghs_direct` native で `24,931` 個 / `1.37 MB`、Wasm で総計 `50,672` 関数・Element セクション `74.8 KB`）。`aarch64.rs:4240-4269` の `_mimoid_dispatch` 巨大分岐表は `peghs_direct` の実行時サンプルの `4.22%` を消費する `[P4]`。
- **非インライン RC 呼出**: `aarch64.rs:1468-1537,6041-6066` は全 `Dup`/`Drop` を `bl __mimoid_dup` / `bl __mimoid_drop` 経由で呼び出し、毎回ポインタ範囲、アライン、および immortal 検査を実行する。なお既定の `CompileOptions::concurrency` は `SingleThread`（`options.rs:255`）であり、アトミック命令は既定では発行されない。
- **プロファイラの帰属バグ**: `crates/mimoid-native/src/lib.rs:1218-1219` が `name.starts_with("__mimoid_")` を一括で `runtime_or_entry` と数えるため、ユーザーサンク `__mimoid_thunk_*` が `runtime_or_entry`（`15.84 MB` = `.text` の `64.3%`）へ誤計上されている `[P1]`。

## 統合と分割の設計判断

| 対象 | 判断 | 理由と境界 |
| --- | --- | --- |
| `FrontendExpr`（33 vars）と `CoreExpr`（33 vars） | **分離維持 + 式本体の共有化（かつ `HostCall` 分離）** | `.mcor` のワイヤ形式互換性と内部最適化 IR の進化速度を切り離す方が安全。式定義は共通型またはマクロで重複を消し、`HostCall` と `Perform`（代数的エフェクト）を明確に分離して `CoreExpr` に `SymId` と side table を導入する。 |
| `mssa`（`SsaInst` 48 vars） | **HLIR と LLIR の 2 層へ分割** | **HLIR（型付き SSA）** で CFG 圧縮、型推論、例外/エフェクト解析、サンク/需要、エスケープ、および単一所有権/再利用解析を boxing および RC 挿入より前に完結させる。**LLIR（低レベル SSA）** で明示的 boxing/タグ付き即値、Perceus RC、局所スタック確保、単一表現のコール/クロージャ、および例外チェックを行う。 |
| God-file（`mcore.rs`, `mssa.rs`, `wasm.rs`） | **パス単位でモジュール分割** | `mcore/` は `ir`, `purity`, `effects`, `inline`, `simplify`, `thunk`, `tailrec`, `records`, `prune`, `analysis` へ、`mssa/` は `hlir`, `llir`, `types`, `boxing`, `ownership`, `uniqueness`, `rc`, `escape`, `trampoline`, `cfg`, `analysis`（`BitSet` liveness・RPO・dom・SCC キャッシュ）へ分割する。 |
| サンクおよびクロージャ表現 | **単一セル直接関数ポインタへ統合** | `MakeClosure` + `AllocThunk`（2 セル）+ `__thunk_unit` + `fn_id` + `_mimoid_dispatch` + `24,931` アダプタを廃止し、単一セル `[rc, tag/state/result_traced, direct_code_ptr, captures...]` に統合する。アダプタは真にエスケープする関数のみ生成する。 |

## 優先度付き再設計ロードマップ

| 優先 | 対象（`file:line`） | 変更内容 | 期待効果（実測根拠 / 推定） | リスク | 先行 ADR |
| --- | --- | --- | --- | --- | --- |
| **P0** | `mcore.rs:1371,1460-2365` / `haskell/src/lower.rs:217-292` | `HostCall` を `Perform` から分離し、`program_has_effects` を `Handle` 有無判定へ変更。`analyze_program_effects` の AST クローンとノード毎 `BTreeSet` を撤廃し `BitSet` 化。 | 【実測根拠】`peghs_direct` `nat_opt` の `77.3%`（`13.69s`）、`nat_noopt` の `62.2%`（`37.45s`）。【推定】`< 10 ms` 化。 | 低 | `mcore` `HostCall` 分離 ADR |
| **P0** | `aarch64.rs:6222,6239-6240,2396-2407`, `x86_64.rs:6459,6477-6478`, `wasm.rs:7255,7299-7300,2589-2607` | `result_traced` を `[thunk+12]`/`eval_mask` へ反映し、スカラー結果の無条件 `__mimoid_dup` を廃止。 | 【推定】スカラーサンク force 毎の `__mimoid_dup`（`micro` 6.11%、`peghs` 8.04% の一部）を削減。 | 低 | 不具合修正または単一セルサンク ADR に同梱 |
| **P0** | `mssa.rs:1501-1595`, `mimoid-native/src/lib.rs:880-886,1218-1219`, `wasm.rs:457-463`, `aarch64.rs:4240-4269` | 単一セルサンク（直接 code ptr + `result_traced`）化。エスケープ関数のみアダプタ生成。`_mimoid_dispatch` を直接 `blr` 化。`__mimoid_thunk_*` 帰属バグ修正。 | 【実測根拠】`AllocThunk=18,322`（2 重確保）、アダプタ `24,931` 個 / `1.37 MB`、`_mimoid_dispatch` `4.22%`。【推定】確保数とコードサイズ大幅減。 | 中 | 単一セルサンク・間接呼出 ABI ADR |
| **P1** | `haskell/src/lower.rs:883-900,1765-1778,3780-3787`, `mssa.rs:1244-1262,2268-2428,8954-9075` | `insert_shared_dups` と `propagate_owned_params` を単一所有権/借用解析へ統合し、sharing 健全性を修正して `_hcon` `LetRec` 偽装と `let_strict` の `MutOrHostEffect` 汚染を撤廃。`is_scrutinee_reused` の `field_from` 一律抑止を解除。 | 【実測根拠】`_hcon` `26,116` 箇所、`reuse_allocs=0/42`、`drop` 20〜26% / `alloc` 11〜13% / `free` 8〜15%。 | 高 | Perceus 共有・再利用・借用契約 ADR |
| **P1** | `mssa.rs:528,2521,2704,2749,3062-3090` | グローバル `has_exceptions` をコールグラフ上の `may_throw` 不動点と `TryCatch` 到達範囲へ置換。 | 【実測根拠】`ExcCheck=45,060`（`CondBr` の `83.4%`）。【推定】ブロック数と分岐圧の大幅減。 | 中 | 例外効果解析 ADR |
| **P1** | `mcore.rs:1095-1116,7804-7953,8287-8331,9463-9502` | `inline_small_funcs` に call-site・膨張上限を導入し比較用 `clone()` 廃止。`simplify_core` で dead `LetThunk`/`LetRec` 削除、`Force(Force)`/`Force(Prim)` 畳込み。`unforce_var` シャドーイング修正。需要解析（`Blackhole` 正格化）導入後に `sink_conditional_thunks` 再実行。 | 【実測根拠】`micro` opt 肥大化（`+16%`/`+20%`）、`peghs` `LetRec +69%`、`thunks_strictified=0`。 | 中 | 需要解析・インライン予算 ADR |
| **P2** | `mssa.rs:609-629,6445,7232,7235,8186-8191`, `aarch64.rs:1468-1537,6041-6066` | `mssa` を **HLIR / LLIR** に分割し、`CFG圧縮 → 型推論 → 所有権/一意性 → unboxing/タグ付き即値 → RC → 局所確保` 順へ再配列。`_alloc_ctor_fields` 活用と `analyze_closed_ctor_fields_per_fn` 1 回化。タグ付き即値で `BoxInt` 排除。RC fast-path インライン展開。 | 【実測根拠】`BoxInt=89,508`（83.9:1）、`unknown_vregs=52.9%`、`rc_scalar_skipped=0`、RC 合計約 30〜40%。 | 高 | HLIR/LLIR 分割・タグ付き即値 ADR |
| **P3** | `mcore.rs`, `mssa.rs`, `wasm.rs`, `mssa.rs:425,2021-2034,9224-9262`, `src/lib.rs:446` | God-file のパス単位分割。`break_cyclic_closure_letrecs` の `mcore` 移設と偽 `Cow` 廃止。`BitSet` liveness/dom/SCC 共有解析マネージャ導入。`analyze_local_allocs` 配置統一。`specialize_typeclasses` の本実装または削除。 | 保守性およびコンパイル時間（`infer_vreg_types` 745ms, `cse_ssa` 287ms, `analyze_uniqueness` 234ms, `analyze_local_allocs` 163ms）改善。 | 低〜中 | 内部モジュール境界 ADR |

## ADR と予算の適合性監査への参照

同日付の ADR 違反および予算違反監査の結果（`accepted` 121 件、`accepted-pending` 3 件、`superseded` 9 件、`discarded` 8 件、`ADR 0122 A3` Windows 配布不足、`budget-check --report-from` / `report-ci-failure` 未接続、`docs/scala3/budgets.md` 未接続、`adr-guard` バージョンずれ、`README` ターゲット数漏れ、`docs/roadmap.md` 残置など）は [2026-12-19-conformance-audit.md](../audits/2026-12-19-conformance-audit.md) に `tier1` の指摘をそのまま記録した `[P5]`。

## 観察事実、解釈、仮説および未確認事項

- **観察事実**: 本報告の全 `file:line`、variant 数、ファイル行数、および `/tmp/mimoid-audit-2026-12-19/` に保存された IR 規模と `/usr/bin/time -l` および `/usr/bin/sample` の計測値。
- **解釈**: `_hcon` が `simplify_core` と `contains_matching_alloc` を阻害していること、`let_strict` の `MutOrHostEffect` 刻印が DCE と `ExcCheck` 削減を阻害していること、`runtime_or_entry = 15.84 MB` が `__mimoid_thunk_*` を誤合算しているため「純ランタイム肥大」と読んではならないこと。
- **未確認と仮説**:
  1. `nat_opt`（`17.70s`）と `nat_noopt`（`60.22s`）の `user` 対 `real` 比率（生ログ未保存のため負荷膨張の混入割合は未確認）。
  2. `micro` で `tail_calls_emitted` が `519 → 290` に減った個別パスの寄与。
  3. `peghs_direct_opt.wasm` の最大関数 `index=6664`（`547,436 B`）のシンボル名と生成原因（`inline_small_funcs` による膨張と推定するが未確認）。
  4. `x86_64.rs` における RC 呼出およびジャンプテーブルの詳細（`result_traced` 無視のみ直接確認）。
  5. `lib.rs:1218-1219` 修正後の `__mimoid_thunk_*` 対ランタイム本体の正確バイト内訳。
  6. 各 P0〜P2 施策の実測 CPU、RSS、およびバイナリサイズ削減幅（未実装のためすべて推定）。

## 再現コマンドと生ログ

```sh
# 基準コミット確認
git rev-parse HEAD # 1fafeaa57e43611f8b6bb12fc3139afc0b2e3807

# リリースビルド
cargo build --release --locked --offline
LIBPEGHS_DIR="$PWD/languages/.libpeghs/4ced2f0" CARGO_INCREMENTAL=0 \
  cargo build --locked --offline --release --manifest-path languages/haskell/Cargo.toml

# 採取ログ一式（/tmp/mimoid-audit-2026-12-19/）
# build_mimoid.log, build_mimoid_hs.log
# micro/{micro_nat_noopt.err, micro_nat_opt.err, micro_nat_opt.profile.json, micro_sample_time.err, sample_micro.txt, sample_micro_parsed.txt}
# peghs/{nat_noopt.err, nat_opt.err, wasm_opt.err, nat_opt_ir.txt, other_ir.txt, parse1_time.err, direct1_time.err, parse3_time.err, sample_peghs_parse3.txt, sample_peghs_worker_parsed.txt}
```

## 参考文献

- `[P1]` `tett23/mimoid`（`1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）: `crates/mimoid-ir/src/{frontend_ir.rs,mcore.rs,mssa.rs,options.rs,profiler.rs}`、`crates/mimoid-wasm/src/{wasm.rs,wasm_embed.rs}`、`crates/mimoid-native/src/{lib.rs,aarch64.rs,x86_64.rs}`、`src/lib.rs`、`languages/haskell/src/lower.rs`（参照日: 2026-12-19）。
- `[P2]` `tett23/mimoid` 関連 ADR: [ADR 0124](../adr/0124-haskell-inline-pragma-and-strict-let.md)、[ADR 0125](../adr/0125-unboxed-tuples-sums-and-state-token-elimination.md)、[ADR 0130](../adr/0130-force-unboxed-tuple-sum-scrutinees.md)、[ADR 0141](../adr/0141-update-peg-hs-head-4ced2f0.md)、[ADR 0142](../adr/0142-prelude-scanl-and-overloaded-strings-patterns.md)、[ADR 0143](../adr/0143-fix-strict-record-fields-and-dotted-ctor-lookup.md)。
- `[P3]` `tett23/peg-hs`（`4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`）: `PegHsEntryDirect.hs` ほか `peg-runtime` ソース（参照日: 2026-12-19）。
- `[P4]` ローカル計測生ログ: `/tmp/mimoid-audit-2026-12-19/`（`/usr/bin/time -l`、`/usr/bin/sample` 5s @ 1ms、`mimoid` プロファイル出力と IR ダンプ、計測日: 2026-12-19）。
- `[P5]` [2026-12-19-conformance-audit.md](../audits/2026-12-19-conformance-audit.md)（`tier1` による ADR・予算適合性監査記録、2026-12-19）。
