# ADR 0008: 小関数インライン展開、条件付きサンク沈降、および純粋性に基づく投機的 LICM と CSE

Status: accepted-pending

## 文脈

[ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) および [ADR 0007](0007-native-linear-scan-regalloc.md) により、値種別 `ValType` の基盤とネイティブ向けリニアスキャンレジスタ割り付けが入り、`workloads.json` の `sum_loop` は 5.7 倍、`licm_loop` は 4.9 倍高速化した。
しかし、[レジスタ割り付け後ベンチマーク記録](../benchmarks/2026-12-08-regalloc.md)では `licm_loop` が依然 `14.13 ms`、`lazy_unused` が `2.15 ms` かかっており、ループ本体に残った小関数呼出しやループ不変演算、および未使用分岐前の `where` サンク先行評価が実行時間の大半を占めている。
[試作評価 V2](../research/ir-optimization-and-mold-evaluation.md)では、`mCore` の小関数インライン展開と条件付きサンク沈降、および `mSSA` の投機的 LICM と CSE を組み合わせることで、`licm_loop` のさらなる大幅短縮と `lazy_unused` の実質 0 ms 化を確認した。

本 ADR では、`mCore` の最適化パイプラインと `mSSA` の最適化パスへ小関数インライン展開、条件付きサンク沈降、手続き間純粋性引き継ぎ、投機的 LICM、および CSE と定数畳み込みを導入する設計を定める。

## 調査した事項

現行コードベース（`main` コミット `27f3c0e` 時点）の `mCore` と `mSSA` を確認し、次の 5 点を一次事実として把握した。

- [src/mcore.rs](../../src/mcore.rs)（1994–2037 行）の `run_phase1_passes` は、型クラス単相化、`lower_algebraic_effects`、`strictify_thunks`、`simplify_core`、および `erase_unused_dependent_params` のみを実行しており、非再帰小関数のインライン展開パスを持たない。
- [src/mcore.rs](../../src/mcore.rs)（2595–2625 行）の `strictify_thunks` は、非自己参照かつ `PartialPure` 以下のすべての `LetThunk` を需要や分岐位置を見ずにその場で正格 `Let` へ昇格させている。結果として `lazy_unused` のように片側分岐でしか参照しない重いサンクも分岐の直前で評価される。また同箇所（2612 行）は、昇格後の `Let.purity` を式の実際の純粋性にかかわらず一律 `Purity::TotalPure` と記録している。
- [src/mcore.rs](../../src/mcore.rs)（1974 行）の `infer_expr_purity` は `CoreExpr::App` を呼出し先の純粋性にかかわらず一律 `Purity::PartialPure` と判定している。また、[src/mssa.rs](../../src/mssa.rs)（21–32 行）の `SsaFunc` は `purity` フィールドを持たず、`mCore` が推論した純粋性階層が `mSSA` へ引き継がれていない。
- [src/mssa.rs](../../src/mssa.rs)（212–225 行）の `lower_to_ssa` は `optimize == true` 時に `if_convert_diamonds` だけを実行し、その後 `infer_vreg_types` を呼んでいる。ループ不変式のループ前（`bb0`）への巻き上げ（LICM）、共通部分式削除（CSE）、および定数畳み込みのパスが存在しない。
- [src/mssa.rs](../../src/mssa.rs)（316–340 行）が生成する自己末尾再帰ループでは、`bb0` がループ外プレヘッダであり後続するすべての基本ブロックを支配し、`bb1` がループヘッダ（バックエッジの合流先）となる構造が保たれている。

## 実装すること

本 ADR では、`optimize == true`（`--no-opt` 未指定時）のパイプラインにおいて、以下の 5 項目を実装する。

### 1. 小関数インライン展開とパイプライン再正規化（`src/mcore.rs`）

[src/mcore.rs](../../src/mcore.rs) の `run_phase1_passes` に、非再帰小関数の α 変換付きインライン展開 `inline_small_funcs` を追加する（収束するまで最大 2 周実行する）。

インライン候補とする関数 `f` は、次の条件をすべて満たすものに限る。

- `f.name != "main"` かつ `!f.params.is_empty()`（0 引数定数関数やエントリー関数は対象外とする）。
- 静的呼出しグラフ（`App` および `Closure` の対象関数有向グラフ）上で、`f` から自身へ戻る有向路が存在しない（自己再帰および `is_even` と `is_odd` のような相互再帰の強連結成分に属さない）。
- `f.purity <= Purity::PartialPure` であり、式のノード数が 32 以下かつ `Handle`、`Perform`、`Resume`、`Join`、および `Jump` を含まない。

展開時は引数変数および関数本体内の束縛変数（`Let`、`LetThunk`、`Case` パターン束縛）をすべて一意な新名へ α 変換し、展開先の `is_tail` フラグを本体末尾の `App` または `CallClosure` へ伝播させる。
`OptimizationStats` には展開件数を数える `pub inlined_calls: usize` を追加する。

### 2. 条件付きサンク沈降と `strictify_thunks` の修正（`src/mcore.rs`）

[src/mcore.rs](../../src/mcore.rs) において、`strictify_thunks` の直前に `sink_conditional_thunks` を実行する。
非自己参照かつ `infer_expr_purity(&value) <= Purity::PartialPure` の `LetThunk { name, cycle_mode, value, body }` に対して、`body` の構造に応じ次の沈降と不要除去を行う。

- `body` が `If { cond, then_br, else_br }` で `name` が `cond` に出現しない場合、`then_br` だけに出現するなら `then_br` の内側へ、`else_br` だけに出現するなら `else_br` の内側へ再帰的に沈降させ、`stats.thunks_sunk`（`OptimizationStats` の新規フィールド）を増やす。どちらの枝にも出現しない未使用サンクは削除する。
- `body` が `Case { scrutinee, alts, default }` で `name` が `scrutinee` に出現せず、ただ 1 つの分岐（`alts` の 1 枝または `default` のいずれか）にのみ出現し、その分岐のパターン束縛名と `name` および `value` の自由変数が衝突しない場合、その分岐の内側へ再帰的に沈降させる。
- `body` が正格 `Let { name: b, value: bv, body: inner, purity }` であり、`b != name`、`purity <= Purity::PartialPure`、`name` が `bv` に出現せず、`b` が `value` に出現せず、`value` の自由変数と `b` が衝突しない場合、`Let` の内側 `inner` の位置へ `LetThunk` を押し下げて奥の `If` や `Case` まで到達させる。

あわせて、`strictify_thunks` が `LetThunk` を `Let` へ昇格させる際は、`purity: Purity::TotalPure` と固定せず `infer_expr_purity(&value)` を設定する。

### 3. 手続き間純粋性伝播と `mSSA` への `Purity` 引継ぎ

[src/mcore.rs](../../src/mcore.rs) の `run_phase1_passes` 末尾（`inline_small_funcs`、`sink_conditional_thunks`、`strictify_thunks`、`simplify_core`、および `erase_unused_dependent_params` の後）に、静的呼出しグラフ上の非再帰関数判定を併用した手続き間純粋性計算を追加する。
呼出し先関数が非再帰（自身へ戻る有向路を持たない）かつ `TotalPure` であれば、`CoreExpr::App` も `TotalPure` と判定する。
再帰強連結成分に属する関数への呼出しは非停止の可能性を残すため `PartialPure` 以下にとどめる。

さらに、[src/mssa.rs](../../src/mssa.rs) の `SsaFunc` に `pub purity: Purity` を追加し、`lower_to_ssa` では `CoreFunc.purity` を引き継ぎ、`lower_trampolines` で合成するトランポリン関数は `Purity::PartialPure` とする。

### 4. `mSSA` 投機的 LICM（`licm_ssa`）

[src/mssa.rs](../../src/mssa.rs) に `licm_ssa(func: &mut SsaFunc, stats: &mut OptimizationStats)` を追加し、`optimize == true` のとき `lower_to_ssa` 内で `if_convert_diamonds` の後に実行する。

`licm_ssa` の安全性条件と動作は次のとおりとする。

- **ループ構造判定**: `bb0` の終端が `SsaTerm::Br { target: 1, args: entry_args }` であり、かつ `bb1..` に `1` へ向かうバックエッジが 1 つ以上存在する場合を対象とする。
- **不変仮引数の確定**: `bb1` をターゲットとするすべての後方ジャンプ辺において対応位置の実引数がその仮引数自身 `p` と一致している場合、仮引数 `p` をループ不変と確定し、ループ本体内の `p` の参照を入口引数 `entry_args[i]` へ置換する。
- **巻き上げ可能命令の厳密限定（`TotalPure` 非トラップ非確保のみ）**: 巻き上げ対象は `ConstInt`、`ConstBool`、`UnOp(PrimOp::Neg)`、`BinOp`（`Add`、`Sub`、`Mul`、`Eq`、`Ne`、`Lt`、`Le`、`Gt`、`Ge` のみ）、`Select`、および `Copy` に限定する。ゼロ除算トラップを持つ `Div` と `Mod`、ヒープ確保を伴う `AllocCon`、`AllocReuse`、`MakeClosure`、`Append`、`StrEq`、および未確認関数呼出し `Call` と `Builtin` はループ外への投機的巻き上げ対象に含めない。
- **不動点巻き上げ**: 全オペランドがループ不変集合（`func.params`、不変確定仮引数、`bb0` で定義されたレジスタ、および既に巻き上げたレジスタ）に含まれる巻き上げ可能命令を `bb0` 末尾へ移動し、`stats.licm_hoisted`（`OptimizationStats` の新規フィールド）を増やす。

### 5. `mSSA` CSE と定数畳み込み（`cse_ssa`）および `ValType` 再保証

[src/mssa.rs](../../src/mssa.rs) に `cse_ssa(func: &mut SsaFunc, func_purities: &BTreeMap<String, Purity>, stats: &mut OptimizationStats)` を追加し、`licm_ssa` の直後に実行する。

- **支配関係の活用**: `bb0` は全基本ブロックを支配するため、`bb0` で構築した式テーブルおよび定数テーブルを全後続ブロックの初期テーブルとして継承し、各ブロック内でも先頭から順に CSE とコピー伝播を適用する。
- **対象式と畳み込み**: `ConstInt`、`ConstBool`、`UnOp(Neg)`、純粋 `BinOp`（`Div`/`Mod`/`Append`/`StrEq` 以外。`Add`/`Mul`/`Eq`/`Ne` はオペランド番号昇順へ正規化）、`Select`（`then_val == else_val` 時の短絡含む）、`Copy`（コピー伝播）、および `func_purities.get(callee) == Some(&Purity::TotalPure)` を満たす支配パス上の同一引数 `Call` を重複排除する（`Call` のループ外投機移動は行わない）。また `ConstInt` 同士の純粋 `BinOp` は 64 ビットラップアラウンド（`wrapping_add`、`wrapping_sub`、`wrapping_mul`）と比較結果の `ConstBool` へ定数畳み込みし、削除した命令数を `stats.cse_eliminated` へ加算する。
- **`ValType` 不変条件の維持**: すべての最適化パスおよび `rewrite_non_tail_recursion` / `lower_trampolines` との整合を保つため、`lower_to_ssa` は `if_convert_diamonds`、`licm_ssa`、および `cse_ssa` を終えた後に `infer_vreg_types` を実行し、全関数で `vreg_types.len() == num_vregs` を満たすことを保証する。

`OptimizationStats` の新規 4 フィールド（`inlined_calls`、`thunks_sunk`、`licm_hoisted`、`cse_eliminated`）は `--stats` 出力にも含める。

## 実装しないこと

- 循環 `LetThunk`（`StoreField` と `MakeImmortal`）、一般計算サンクセルのメモ化低下、Perceus `Drop` とフリーリスト解放、および `AllocReuse` テール伝播（次段階のメモリ回収と循環データの ADR で扱う）。
- ループを 2 つ以上持つ関数や任意ネスト CFG 向けの一般支配木計算（現行の自己末尾再帰ループ構造 `bb0 -> bb1` に特化し、一般ループ回転や複数ループ対応は後続 ADR で拡張する）。
- ヒープ確保を伴う `Call` や `LoadField` のループ外投機巻き上げ（不変性保証があってもヒープ割り当て回数の変化を避けるため、今回の投機巻き上げはスカラー非確保演算のみに留める）。
- `mCore` の Aegraph 融合や `SpecConstr`、および Small-Int ハイブリッド範囲特化。

## 不変条件

- I1: 非再帰かつノード数 32 以下の純粋小関数呼び出しは `optimize == true` のとき展開されて `stats.inlined_calls >= 1` となり、自己再帰関数および相互再帰強連結成分（例: `is_even` と `is_odd`）に属する関数は `inline_small_funcs` によって展開されず既存の `TailCall` と `return_call` の契約を保つ。
- I2: 片側の分岐（`If` または 1 枝のみの `Case`）でのみ使われる非自己参照 `PartialPure` 以下の `LetThunk` は `strictify_thunks` の前にその分岐内側へ沈降して `stats.thunks_sunk >= 1` となり、未使用分岐を通らない実行経路ではサンク内の計算が一度も実行されない。
- I3: ゼロ除算（`Div`、`Mod`）およびメモリ確保や関数呼び出しを伴う命令は `licm_ssa` によって未実行またはループ外へ投機巻き上げされず、不変かつ非トラップの `TotalPure` 演算だけが `bb0` へ移動して `stats.licm_hoisted >= 1` となる。また、支配ブロックおよび同一ブロック内の重複純粋式と `TotalPure` な定数演算は `cse_ssa` で統合または畳み込まれて `stats.cse_eliminated >= 1` となる。
- I4: `--no-opt`（`optimize == false`）指定時は `inline_small_funcs`、`sink_conditional_thunks`、`licm_ssa`、および `cse_ssa` がすべてスキップされ（関連 stats が `0`）、`optimize == true` 時も含めて全 `SsaFunc` が [ADR 0006 I2](0006-benchmark-harness-and-mssa-valtype.md)（`vreg_types.len() == num_vregs`）と `SsaFunc.purity` 整合を満たす。
- I5: [benchmarks/workloads.json](../../benchmarks/workloads.json) の全 6 ワークロード（特に `licm_loop` と `lazy_unused`）が Wasm およびネイティブ（ARM64 実機と x86_64 機械語生成）で期待結果を返し、既存の全結合テスト群（`poc_adr0002`、`poc_adr0003`、`trampoline_adr0004`、`benchmark_and_valtype_adr0006`、`regalloc_adr0007`）と全 7 ターゲットのビルドが回帰なく通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 非再帰小関数 `helper_step`（32 ノード以下）を呼ぶ `licm_loop` と相互再帰 `is_even`/`is_odd` | `helper_step` は展開されて `inlined_calls >= 1`、`is_even`/`is_odd` は展開されず相互 `TailCall` を維持する | I1 |
| `x > 0` 時に参照されない重い `where` サンク `heavy = sum_loop 1000000 0` を持つ `lazy_unused`（`If` / `Let` + `If` / `Case` 経由） | `heavy` が `else` 分岐内側へ沈降して `thunks_sunk >= 1` となり、`x = 100000` 実行時に `sum_loop` が一切走らない | I2 |
| ループ不変式 `a * 3 + b * 7` とループ内条件分岐側のゼロ除算 `a / 0` を併せ持つループ | 純粋式は `bb0` へ巻き上げられて `licm_hoisted >= 1` となり、ゼロ除算はループ内に留まり実行条件不成立時にトラップしない | I3 |
| 同一の純粋演算や定数計算を含む分岐および支配ブロック | 重複式と定数計算が削減されて `cse_eliminated >= 1` となる | I3 |
| 同一モジュールに対する `--no-opt` 実行と `--dump-mssa` 検証 | 4 つの新規統計がすべて `0` に保たれ、すべての関数で `vreg_types.len() == num_vregs` が成立する | I4 |
| `benchmarks/workloads.json`（全 6 ワークロード）および全既存結合テスト | 期待値一致のうえ `licm_loop` のループ内不変演算と `lazy_unused` の先行実行が消滅し、全 7 ターゲットを通過する | I5 |

## 受けいれ条件

- A1: `tests/opt_inlining_licm_adr0008.rs` に `adr0008_i1_...` から `adr0008_i5_...` のテストを実装し、小関数インライン展開と相互再帰非展開、分岐内へのサンク沈降（`If`、`Let` 越え、`Case`）、`Div`/`Mod` を巻き上げない安全投機 LICM、支配関係付き CSE と定数畳み込み、`--no-opt` 分離、および全 7 ターゲット通過を検証する。
- A2: `sh scripts/run-benchmarks.sh` を実行して V2 相当の計測結果を `docs/benchmarks/` に新しいスナップショットとして記録し、[レジスタ割り付け後ベンチマーク記録](../benchmarks/2026-12-08-regalloc.md) と比べて `licm_loop` と `lazy_unused` の大幅な高速化を確認する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、`sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、および `adr-guard` がすべて成功する。

## テスト設計

- **TDD 手順**: 実装前に `tests/opt_inlining_licm_adr0008.rs` へ `adr0008_i1_...` から `adr0008_i5_...` のテスト（`OptimizationStats` の `inlined_calls`、`thunks_sunk`、`licm_hoisted`、`cse_eliminated`、`SsaFunc.purity`、`lazy_unused` の `sum_loop` 非実行検証、および `Div` 非投機巻き上げテストを含む）を先に追加し、API 未定義または現行動作での失敗を確認してから、[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)、[src/lib.rs](../../src/lib.rs)、および関連箇所を実装する。
- **I1–I4（最適化安全性と型および純粋性の維持）**: `lazy_unused` と同様の構造で `else` 側にトラップする関数またはゼロ除算（`1 / 0`）を置いたサンクが `then` 実行時にトラップせず正常終了することを Wasm（`node`）およびホストネイティブで実行確認し、沈降が未到達エラーを顕在化させないことを確かめる。同様に、ループ内の条件分岐内でだけ到達する `a / 0` が `licm_ssa` によって `bb0` へ持ち上げられないことも確認する。
- **I5 と A2（ベンチマーク実行比較）**: すべてのテスト通過後、`sh scripts/run-benchmarks.sh` をフル実行して実測値を `docs/benchmarks/` に保存する。

## トレードオフ

- **ループ構造を自己末尾再帰 `bb0 -> bb1` に限定した理由**: 一般 CFG の Dominator Tree とループ検出全体を構築する代わりに、すでに `lower_func` が生成する明確な `bb0`（全ブロック支配）と `bb1`（自己末尾ループヘッダ）構造を利用することで、複雑さとバグ混入面を最小化しつつ関数型コードの大半の反復ループをカバーできる。将来一般ループや二重ループを扱う場合は支配木パスへ拡張する。
- **インライン展開の上限を非再帰 32 ノード以下に絞る理由**: 無制限な展開はコードサイズ増大と [ADR 0001](0001-ci-docs-only-and-time-budget.md) のコンパイル時間予算超過を招くため、小さなヘルパ関数の露出を優先する保守的な上限を置いた。

## 参考文献

- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md)
- [回帰ベンチマーク計測（2026-12-08: リニアスキャンレジスタ割り付け後）](../benchmarks/2026-12-08-regalloc.md)
- [LLVM の最適化手法と純粋性と可変性制限による高速化の調査](../research/llvm-optimizations-and-purity.md)
- [`mimoid` において不要な LLVM IR 要素と必要な特有最適化の整理](../research/llvm-ir-unneeded-elements.md)
- [ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換](0004-auto-trampoline-fallback.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0007: ネイティブ（AArch64 と x86_64）リニアスキャンレジスタ割り付け](0007-native-linear-scan-regalloc.md)
