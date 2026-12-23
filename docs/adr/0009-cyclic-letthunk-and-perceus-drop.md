# ADR 0009: 循環 LetThunk、テール保持 FBIP 再利用、および Perceus 参照カウント解放

Status: superseded [{"part":"不変条件 I4 における tree_fbip のフリーリストヒット検証","by":["docs/adr/0014-bounded-direct-recursion-with-trampoline-fallback.md"],"kind":"replace"},{"part":"不変条件 I2 のうち、一般の構築子の ptr_mask は HeapPtr の欄だけにビットを立てるという部分","by":["docs/adr/0053-uniform-representation-for-values-in-untyped-positions.md"],"kind":"replace"},{"part":"循環する束縛のセルを `MakeImmortal` で不死にすること","by":["docs/adr/0209-reclaim-cyclic-lazy-values.md"],"kind":"replace"}]

## 文脈

[ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) で値種別 `ValType` が、[ADR 0007](0007-native-linear-scan-regalloc.md) と [ADR 0008](0008-inlining-thunk-sinking-and-ssa-licm-cse.md) でネイティブレジスタ割り付けおよびインライン展開、サンク沈降、投機的 LICM と CSE が導入された。
しかし、現行 `main` では `SsaInst::Dup` と `SsaInst::Drop` が全ターゲットで空処理のままであり、また `Case` の再利用トークンが自己末尾ループと関数引数位置へ伝播していないため、`list_fbip` や `tree_fbip` でヒープ回収と再利用が十分に働いていない。
さらに、`ones = ICons 1 ones` のような循環 `LetThunk` は未対応のため [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json) が依然コンパイルエラーになる。

本 ADR では、[試作評価のまとめ](../research/ir-optimization-and-mold-evaluation.md) V3 および V4 の知見に基づき、テール保持型 FBIP 再利用、`TAG_TRAMP_PACK` と `ptr_mask` を備えた Perceus `Dup` と `Drop` の実コード生成、および `StoreField` と `MakeImmortal` による循環 `LetThunk` 対応を本体へ導入する。
あわせて、本 ADR の採択および実装に伴い [ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) の「不変条件 I5 における `cyclic_ones` の扱い」をコンパイル成功および実行検証へ更新する。

## 調査した事項

現行コードベース（`main` コミット `2405f22` 時点）の `mSSA` と各ターゲットバックエンドを調査し、次の 5 点を一次事実として把握した。

- [src/mssa.rs](../../src/mssa.rs)（589–595 行、617–647 行）の `lower_tail_expr` における `CoreExpr::Case` は、`maybe_emit_reuse` が再利用トークンを返した分岐で `lower_tail_expr` ではなく `lower_val_expr`（591 行）を呼ぶため、`App { is_tail: true, .. }` が自己末尾再帰ループ `Br` へ低下できなくなる。さらに同ファイル（636–647 行、716–840 行）では `contains_matching_alloc` と `lower_val_expr` が `App` および `CallClosure` の引数内にある `MakeCon` へ `reuse_token` を伝播していない。
- [src/mssa.rs](../../src/mssa.rs)（492–499 行、708–715 行）の `CoreExpr::LetThunk` 低下処理は、常に `value` を先に評価してから `env` へ `name` を束縛しているため、自己参照を含む `ones = ICons 1 ones` で `unbound variable` エラー（676 行）が発生する。
- [src/mssa.rs](../../src/mssa.rs)（1764–1767 行、1817–1820 行）の `lower_trampolines` は、トランポリン起動用の借用引数パック `pack` に `tag: 0` の `AllocCon` を生成しており、所有フィールドを持つ一般 ADT コンストラクタとタグだけでは識別できない。また `tramp_loop` および `__tramp_thunk` で役目を終えた `Bounce`、クロージャ、およびパックを `Drop` していない。
- [src/wasm.rs](../../src/wasm.rs)（2147–2175 行）、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1624–1641 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1631–1648 行）の `emit_init_con_fields` は、いずれもコンストラクタヘッダ 16 バイトのうちオフセット 0（`rc`）、4（`tag`）、8（`arity`）だけを設定し、オフセット 12 の 4 バイト領域が未使用のまま残っている。
- [src/wasm.rs](../../src/wasm.rs)（1942 行）、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（1477 行）、および [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（1484 行）のいずれでも `SsaInst::Dup` と `SsaInst::Drop` が空処理となっており、ネイティブ（`--emit obj`）用の `__mimoid_dup` および再帰解放付き `__mimoid_drop` ランタイムが存在しない。

## 実装すること

本 ADR では、次の 4 項目を設計して実装する。

### 1. テール位置を保つ FBIP 再利用（`AllocReuse`）伝播

[src/mssa.rs](../../src/mssa.rs) の `lower_tail_expr` が `mut reuse_token: Option<(VReg, usize)>` を引数に受け取り、末尾再帰性および自己ループ低下を壊さずに再利用トークンを伝播する。

- `CoreExpr::Case` の分岐内で `maybe_emit_reuse` が有効なトークンを生成したときも、引き続き `lower_tail_expr`（`reuse` 付き）で低下させる。ただし、元の `scrutinee` が `CoreExpr::Var(scrut_var)` であり、分岐本体 `alt.body` 内に `scrut_var` 自身の参照が残っている場合は破壊的再利用による誤用を防ぐため `maybe_emit_reuse` を発動させない。
- `contains_matching_alloc` は `MakeCon` だけでなく `Let`、`LetThunk`、`If`、`Assume`、`App` の引数群、および `CallClosure` の引数群を再帰探索する。
- `lower_tail_expr` と `lower_val_expr` は、`If` では各枝へ独立にトークンを渡し、`Let` や `LetThunk` の `value` と `App` や `CallClosure` の各実引数では `reuse_token.take()` により最初の適合箇所で 1 回限りトークンを消費する（残余式と他引数では `None` を渡す）。消費したトークンは直ちに `AllocReuse` になり、未使用のままで分岐を抜ける経路は未消費として扱われる。
- `alloc_reuse` 挿入回数を把握するため、`OptimizationStats` の既存 `reuse_allocs` に加えて実行時のトランポリンおよび `Drop` 統計用に `pub rc_drops_emitted: usize` と `pub rc_scalar_skipped: usize` を追加し、`--stats` で観測できるようにする。

### 2. トランポリン専用タグ `TAG_TRAMP_PACK` とセル解放挿入

[src/mssa.rs](../../src/mssa.rs) に定数 `pub const TAG_TRAMP_PACK: u32 = 0x5452_504B;` を定義し、`lower_trampolines` の引数パック（`TailCall` 用と `TailApplyClosure` 用）の `AllocCon` タグを `0` から `TAG_TRAMP_PACK` へ変更する。

また `lower_trampolines` は、`tramp_loop` で不要になった `Bounce`（`TAG_TRAMP_DONE` と `TAG_TRAMP_MORE`）およびそこから取り出した `step_thunk` クロージャ、ならびに `__tramp_thunk` と `__tramp_apply_step_*` でフィールドを取り出し終えた引数パック `pack` に対して `SsaInst::Drop` を挿入する。
加えて、関数内の `ValType` が `Scalar` でない不要一時値（`Lower` 時に明確な一時クロージャや `AllocCon` を伴うトランポリン合成領域）にも借用境界と矛盾しない `Drop` を挿入し、後続のバックエンドが不要セルを即座に返却できるようにする。

### 3. コンストラクタ `ptr_mask` と `__mimoid_dup` / `__mimoid_drop` のコード生成

全ターゲットのコンストラクタヘッダ構造（`16 + fields.len() * 8` バイト）において、オフセット 12 の 4 バイト領域を **ポインタビットマスク `ptr_mask: u32`** として定義し、全ターゲットの `emit_init_con_fields` で初期化する。

- `tag` が `TAG_TRAMP_DONE`、`TAG_TRAMP_MORE`、または `TAG_TRAMP_PACK` であるセルは、内部フィールドの解放責務をトランポリン側の明示 `Drop` に委ねる（および借用パック内の借用済み要素誤解放を防ぐ）ため、`ptr_mask = 0` とする。
- 一般のコンストラクタ生成（`AllocCon` と `AllocReuse`）では、`idx < 32` かつ `func.vreg_types.get(fields[idx]) == Some(&ValType::HeapPtr)` であるビット位置 `idx` に `1` を立てた 32 ビット整数をオフセット 12 へ書き込む。

`SsaInst::Dup` と `SsaInst::Drop` のコード生成方針は次のとおりとする。

- **スカラー省略**: `func.vreg_types.get(src) == Some(&ValType::Scalar)` の場合、全ターゲットで `Dup` と `Drop` の命令生成を完全に省略する（`stats.rc_scalar_skipped` へ記録する）。
- **ネイティブ AArch64 と x86_64 の `--emit obj` 出力**: [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) と [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) の両ランタイムに `__mimoid_dup` と `__mimoid_drop` を生成する。`__mimoid_dup` と `__mimoid_drop` はポインタが `0xFFF` 以下または 8 バイト非整列の値を安全に無視し、ヘッダオフセット 0 の `rc <= 0` または `rc == i32::MAX`（不死オブジェクト）をスキップする。`__mimoid_drop` は `rc` を 1 減らして `0` になった際、`tag != TAG_CLOSURE` ならオフセット 12 の `ptr_mask` の立ちビットごとにフィールドを読み出して再帰的に `__mimoid_drop` を呼び、最後に末尾ジャンプで外部 `_free`（macOS）または `free`（Linux）を呼ぶ。
- **ネイティブ `--emit exe` と Wasm 出力**: 外部 C ライブラリをリンクしないスタンドアロン実行バイナリと Wasm モジュールでは外部 `free` を呼ばないため、`__mimoid_drop` では `rc` 減算による再利用判定（`DropReuse` と `AllocReuse` の連携）と不死保護を保ったうえで外部解放シンボル参照を発行しない。また [src/native/mod.rs](../../src/native/mod.rs) のレジスタ割り付けでは、`SsaInst::Dup` と `SsaInst::Drop` が `vreg_types[src] != Scalar` のとき内部呼出し（`is_call = true`）を伴う扱いを保ち、解放対象以外の生存レジスタを保護する。

### 4. `StoreField`、`MakeImmortal`、および循環 `LetThunk` のサポート

[src/mssa.rs](../../src/mssa.rs) の `SsaInst` に次の 2 命令を追加し、[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)、および [src/native/mod.rs](../../src/native/mod.rs)（`inst_defs_uses`、定義および使用集合）へ対応を追加する。

```rust
StoreField {
    obj: VReg,
    byte_offset: usize,
    val: VReg,
},
MakeImmortal {
    obj: VReg,
},
```

`lower_val_expr` および `lower_tail_expr` が自己参照（`occurs_in(name, value)`）を持つ `CoreExpr::LetThunk { name, value, body, .. }` を処理する際、次のように低下させる。

1. `value` が `CoreExpr::MakeCon { tag, fields, .. }` または `CoreExpr::Closure { func, captures }` である場合、まずダミー値 `0` で埋めたセルを `AllocCon` または `MakeClosure` で割り当てて `ValType::HeapPtr` として記録し、`MakeImmortal { obj: cell }`（ヘッダオフセット 0 の `rc` へ `i32::MAX` を書き込み）を発行する。
2. `env` へ `name -> cell` を束縛した状態で各フィールドまたはキャプチャ式を順に低下させ、`StoreField`（コンストラクタは `16 + idx * 8`、クロージャは `24 + idx * 8`）で書き戻す。
3. その後に `body` を低下させる。なお、コンストラクタまたはクロージャ以外の自己参照循環（一般計算サンク）が検出された場合は従来どおり未解決エラーを返し、パニックさせない。

これに伴い、[benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json) が全 7 ターゲットでコンパイル成功し、Wasm（`node`）およびホストネイティブ実機で期待値 `10000`（`--quick` 時は `100`）を返すようになる。
そのため、[scripts/run-benchmarks.sh](../../scripts/run-benchmarks.sh) を更新し、`cyclic_ones.json` のコンパイルに成功したときは Wasm とネイティブ（`-DWITH_CYCLIC_ONES`）の両方で実行時間とメモリ統計を計測するようにする。

## 実装しないこと

- コンストラクタとクロージャ構築以外の一般計算式による自己または相互循環 `LetThunk` の遅延メモ化サンクセル（`Blackhole` / `StrictCycleError` タグ判定とサンク `Force` 生成。将来の専用 ADR で拡張する）。
- スタンドアロンバイナリ（`--emit exe`）および Wasm 線形メモリ内への汎用フリーリストアロケータ内蔵（本 ADR では Wasm 側メモリ削減をテール保持 `AllocReuse` に委ね、フリーリスト解放は `--emit obj` の C ランタイム連携経路を主対象とする）。
- `TAG_CLOSURE` 内の所有キャプチャ変数を辿るクロージャ専用 `ptr_mask`（本 ADR ではトランポリンステップクロージャと循環不死クロージャを含め安全側としてクロージャ内部の連鎖再帰解放を行わず、クロージャセル本体だけを解放する）。
- `ExactInt` と `ExactRat` の `SmallInt` タグ実行時実装、および `mold` ライブラリ連携。

## 不変条件

- I1: `Case` 分岐末尾にある末尾再帰呼び出し（例: `rev_inc t (ICons (h + 1) acc)`）の引数位置にある適合コンストラクタ構築は、`reuse_token` 消費により `SsaInst::AllocReuse` へ低下しつつ関数自身の自己ループ（`SsaTerm::Br`）を維持し、`scrutinee` が分岐内に残る場合は破壊的再利用を行わない。
- I2: トランポリンで生成される引数パックは `tag == TAG_TRAMP_PACK` を持ち、`TAG_TRAMP_DONE`、`TAG_TRAMP_MORE`、および `TAG_TRAMP_PACK` のヘッダオフセット 12（`ptr_mask`）は常に `0` となる。また一般コンストラクタの `ptr_mask` は `ValType::HeapPtr` フィールドに対応するビット位置だけが `1` に設定される。
- I3: `SsaInst::Dup` と `SsaInst::Drop` は `vreg_types[src] == ValType::Scalar` に対して機械語および Wasm 命令を出力せず、AArch64 と x86_64 の `--emit obj` ランタイムにおける `__mimoid_drop` は `rc == i32::MAX`（不死）および非ポインタ値をスキップしつつ `ptr_mask` に従って再帰解放と `free` 呼び出しを行う。
- I4: [benchmarks/workloads.json](../../benchmarks/workloads.json) の `list_fbip`（200 × 1000）において、Wasm 合計メモリ増加量が [直前スナップショット](../benchmarks/2026-12-08-inlining-licm.md) の `38600704 B` から 90% 以上削減（`3860070 B` 以下）され、ARM64 ネイティブ `--emit obj` 計測でも `list_fbip` 確保回数が 90% 以上削減（`20120` 回以下）および `tree_fbip` / `non_tail` でフリーリスト再利用ヒット（`hits > 0`）が発生する。
- I5: 自己参照の `CoreExpr::LetThunk`（`MakeCon` および `Closure`）は `MakeImmortal` と `StoreField` を用いて全 7 ターゲットへコンパイル成功し、循環リスト走査 [benchmarks/cyclic_ones.json](../../benchmarks/cyclic_ones.json)（`run_cyclic_ones(10000)`）は Wasm と ARM64 ネイティブ実機で `10000` を返す（これは [ADR 0006 I5](0006-benchmark-harness-and-mssa-valtype.md) における `cyclic_ones` エラー期待規定を置き換える）。
- I6: [Cargo.toml](../../Cargo.toml) の外部依存ゼロ制約、全 7 ターゲットビルド、既存の全結合テスト（`adr0006_i5` の `cyclic_ones` 契約変更反映後）、および `run-benchmarks.sh`（`--quick` 含む 7 ワークロード）が回帰なく通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `list_fbip`（`rev_inc t (ICons (h + 1) acc)`）と `scrutinee` を本体で直接参照する `Case` | `rev_inc` は自己ループ `Br` と `AllocReuse` を両立し、Wasm メモリと ARM64 確保回数が 90% 以上減る。`scrutinee` 残存ケースは `AllocReuse` されない | I1, I4 |
| `list_fbip`、`tree_fbip`、`non_tail`、および相互非末尾再帰（トランポリン経路） | 引数パックに `TAG_TRAMP_PACK` と `ptr_mask == 0` が設定され、ARM64 フリーリスト計測で `hits > 0` とピーク生存量低下が確認される | I2, I3, I4 |
| `Scalar` レジスタの `Dup`/`Drop` および不死セル（`MakeImmortal`）への `__mimoid_drop` | `Scalar` の `Dup`/`Drop` はコード生成が 0 命令であり、不死セルの `rc` は不変のまま解放されない | I3, I5 |
| `benchmarks/cyclic_ones.json`（`ones = ICons 1 ones`）と自己循環クロージャ `LetThunk` | 全 7 ターゲットへコンパイル成功し、Wasm と ARM64 で `run_cyclic_ones(10000) == 10000`、確保回数 1 回（32 B）で完走する | I5 |
| 非コンストラクタかつ非クロージャの自己循環 `LetThunk` と既存全スイート | 未対応の循環式はパニックせず `CompileError` を返し、全 7 ターゲットビルドが通る | I5, I6 |

## 受けいれ条件

- A1: `tests/cyclic_and_perceus_adr0009.rs` に `adr0009_i1_...` から `adr0009_i6_...` のテストを実装し、テール保持型 `AllocReuse` と `scrutinee` 残存保護、`TAG_TRAMP_PACK` と `ptr_mask`、スカラー `Dup`/`Drop` 省略と不死保護、ARM64 実機（`driver.c` のフリーリストヒット検証と `list_fbip` 確保数 90% 以上削減）と x86_64 `free` 呼び出し ELF64 生成、および `cyclic_ones.json` 全 7 ターゲット通過と Wasm/ARM64 実行をすべて検証する。
- A2: [ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) のステータスを部分置換（`{"part":"不変条件 I5 における cyclic_ones の扱い","by":["docs/adr/0009-cyclic-letthunk-and-perceus-drop.md"],"kind":"replace"}`）へ更新し、`tests/benchmark_and_valtype_adr0006.rs` から `cyclic_ones` のエラー検証を `tests/cyclic_and_perceus_adr0009.rs` へ移す。
- A3: `sh scripts/run-benchmarks.sh` をフル実行して 7 ワークロードすべての実測値（V3 + V4 相当）を `docs/benchmarks/` に記録し、[直前スナップショット](../benchmarks/2026-12-08-inlining-licm.md) からのメモリおよび速度改善を確認する。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --locked --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、全 7 ターゲットの `cargo check`、`sh scripts/ci/docs-refs.sh`、`sh scripts/ci/test.sh`、および `adr-guard` がすべて成功する。

## テスト設計

- **TDD 手順**: 実装前に `tests/cyclic_and_perceus_adr0009.rs` へ `adr0009_i1_...` から `adr0009_i6_...` のテストを先に追加し、`TAG_TRAMP_PACK` / `StoreField` / `MakeImmortal` 未定義および `cyclic_ones.json` コンパイルエラーと `list_fbip` メモリ量超過による失敗を確認してから実装へ進む。
- **I1–I4（Perceus 解放、FBIP、および x86_64 / ARM64 検証）**: ARM64 実機では `benchmarks/driver.c` と同じ 8 段階フリーリスト計測ドライバを用いて `list_fbip` 確保数と `tree_fbip` / `non_tail` のフリーリストヒット数を実測検証し、Wasm では `node` 上で `list_fbip` 線形メモリ増分が `3860070 B` 以下であることを自動検証する。x86_64 については `--emit obj` 出力 ELF64 のシンボルおよび外部再配置に `__mimoid_drop` と `free`、および `StoreField` / `MakeImmortal` 機械語が含まれることを検証する。
- **I5–I6 と A2–A3（[ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) 整合と全ベンチマーク記録）**: 実装と同時に `tests/benchmark_and_valtype_adr0006.rs` の `cyclic_ones` 期待値を整理し、採択後の実装 PR にて [ADR 0006](0006-benchmark-harness-and-mssa-valtype.md) ステータスの部分置換を記録したうえで、`sh scripts/run-benchmarks.sh` フル実行結果を `docs/benchmarks/` へ保存する。

## トレードオフ

- **クロージャの `captures` 再帰解放を今回見送る理由**: トランポリンステップや高階関数部分適用では借用キャプチャと所有キャプチャが混在するケースがあり、一般コンストラクタのような静的 `Decl::Data` フィールド型と別の所有権解析が必要になる。今回はクロージャの循環自己破壊と二重解放を確実に防ぐため `TAG_CLOSURE` は本体解放のみとし、一般クロージャ内キャプチャの再帰解放は将来のクロージャ解析 ADR へ分離した。
- **循環 `LetThunk` の対象を `MakeCon` と `Closure` に限定する理由**: これだけで無限リストや自己参照クロージャが 1 セル固定で動作する一方、計算サンク（`Blackhole` メモ化セル）のような実行時タグ分岐や `Force` 呼び出し生成を現行の厳格関数パスへ混ぜずに済む。

## 参考文献

- [IR 設計と高速化最適化および `mold` ライブラリ利用の試作評価](../research/ir-optimization-and-mold-evaluation.md)
- [回帰ベンチマーク計測（2026-12-08: インライン展開、サンク沈降、投機的 LICM と CSE 後）](../benchmarks/2026-12-08-inlining-licm.md)
- [`mimoid` において不要な LLVM IR 要素と必要な特有最適化の整理](../research/llvm-ir-unneeded-elements.md)
- [ADR 0004: 末尾再帰最適化不可時の自動トランポリン変換](0004-auto-trampoline-fallback.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0008: 小関数インライン展開、条件付きサンク沈降、および純粋性に基づく投機的 LICM と CSE](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- Alex Reinking et al., *Perceus: Garbage Free Reference Counting with Reuse*, PLDI 2021.
