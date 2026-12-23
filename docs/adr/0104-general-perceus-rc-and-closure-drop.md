# ADR 0104: 汎用 Perceus 参照カウント挿入とクロージャ捕捉領域の解放

Status: superseded [{"part":"I2 のうち、is_local == true の AllocCon の部分","by":["docs/adr/0174-keep-local-constructor-fields-alive.md"],"kind":"replace"},{"part":"「局所割当との連携」の、Dup と Drop を削除する既存の処理を維持するという部分","by":["docs/adr/0174-keep-local-constructor-fields-alive.md"],"kind":"replace"},{"part":"SmallInt を参照カウントの対象から除くという部分","by":["docs/adr/0174-keep-local-constructor-fields-alive.md"],"kind":"replace"},{"part":"「`as_exe == true` はプロセス終了まで解放しない」こと","by":["docs/adr/0239-reclaim-values-in-native-executables.md"],"kind":"replace"}]

## 文脈

[ADR 0092](0092-mssa-perceus-uniqueness-and-local-alloc.md) により、`mSSA` は静的検証済み一意性に基づく分岐無し `AllocReuse` と非脱出セルの局所割当を備えた。
しかし、実際のワークロードや Emet パーサ相当の生成コードを `StaticLib` と `Wasm` で実行すると、再利用されないヒープセルやクロージャが回収されずにメモリリークが発生する（[調査報告](../research/2026-12-17-memory-leak-survey.md)）。

このリークは、汎用 Perceus `Drop` 挿入パスの欠如と、ランタイムの `__mimoid_drop` における `TAG_CLOSURE` および `TAG_TRAMP_MORE` のキャプチャ走査省略という 2 つの独立した欠陥に起因する。
本 ADR は、`src/mssa.rs` への汎用 Perceus `Dup` および `Drop` 挿入パスの追加、3 バックエンドすべての `__mimoid_drop` におけるクロージャ捕捉領域の再帰解放、ならびに `StaticLib` と `Wasm` 双方での `__mimoid_heap_in_use() == 0` 回帰テストを定める。

## 調査した事項

現行コードベース（`src/mssa.rs`、`src/builtins.rs`、`src/lib.rs`、`src/native/aarch64.rs`、`src/native/x86_64.rs`、および `src/wasm.rs`）を直接確認し、次の事実を一次事実として確かめた。

- `src/mssa.rs:587-595` の `lower_to_ssa` 系パイプライン内で呼び出されている RC 関連パスは、`insert_shared_dups`（587 行）、`analyze_uniqueness_and_branchless_reuse`（589 行）、および `insert_pub_bytes_param_rc`（595 行）のみである。
- `src/mssa.rs:1751-1798` の `maybe_emit_reuse` は、`arity > 0 && contains_matching_alloc(body, arity)` を満たす `Case` 分岐に対してのみ `SsaInst::DropReuse` を発行し、再利用先のない破棄に対して `SsaInst::Drop` を発行しない。
- `src/mssa.rs:1803-1855` の `insert_shared_dups` は、非借用引数へ渡した後に生存する `VReg` へ `SsaInst::Dup` を挿入するが、`SsaInst::Drop` は発行しない。
- `src/mssa.rs:4849-4868` の `lower_trampolines` はトランポリンループのバウンスセル `loop_b` に対してのみ `SsaInst::Drop` を発行し、`src/mssa.rs:6984-7124` の `insert_pub_bytes_param_rc` は `is_pub && name != "main"` の関数の `ValType::Bytes` 引数（`!is_vreg_reused`）に限定して `Dup` と `Drop` を挿入している。
- `src/mssa.rs:7220-7350` の `analyze_uniqueness_and_branchless_reuse` は、`MakeImmortal` されたレジスタを `immortal` 集合へ収集し、`DropReuse` の一部を `guaranteed_unique: true` の `AllocReuse` へ置き換える。
- `src/lib.rs:883-894` のパイプラインでは `lower_to_ssa` 系の後に `lower_trampolines`（883 行）と `analyze_local_allocs`（893 行）が実行され、`src/mssa.rs:7621-7683` の `analyze_local_allocs` は `is_local = true` と判定した `AllocCon` とその `Copy` 伝播先の `Dup` および `Drop` を削除する（7675–7680 行）。
- `src/builtins.rs:4-34` の `ValType::may_be_heap_ptr` は `HeapPtr`、`SmallInt`、`HostOpaque`、`Bytes`、および `Unknown` に対して `true` を返し、`src/mssa.rs:6736-6740` の `verify_uniform_representation` は `MakeClosure` の `captures` に raw 型が含まれないことを検証する。
- `src/native/aarch64.rs:1443-1451`、`src/native/x86_64.rs:1417-1425`、および `src/wasm.rs:1793-1809` の `__mimoid_drop` は、`TAG_CLOSURE` と `TAG_TRAMP_MORE` のタグを検出すると子要素走査をスキップして本体解放（`do_free` またはフリーリスト返却）へ直接分岐する。
- `src/native/aarch64.rs:5090-5154`、`src/native/x86_64.rs:4991-5057`、および `src/wasm.rs:6295-6400` の `MakeClosure`（`TAG_CLOSURE`）と `MakeBounceClosure`（`TAG_TRAMP_MORE`）は、いずれも `[0: rc, 4: tag, 8: cap_count, 12: total_arity, 16: fn_id, 20: step_fn_id, 24 + i * 8: captures[i]]` のレイアウトで確保する。
- `src/native/aarch64.rs:1405-1411` と `src/native/x86_64.rs:1380-1387` の `__mimoid_drop` は、先頭で `ptr <= 0xFFF` または `(ptr & 7) != 0` の値を早期リターンで無視するポインタガードを持つ。

## 実装すること

### 1. 汎用 Perceus `Dup` と `Drop` 挿入パスの実装

`src/mssa.rs` において、`insert_uniform_boxing` の直後（`insert_pub_bytes_param_rc` を包含して置き換える位置、かつ `lower_trampolines` および `analyze_local_allocs` より前）に汎用 Perceus 参照カウント挿入パス `insert_perceus_rc` を実装する。
このパスは既存の `compute_liveness` を用いて各ブロックおよび各命令の生存区間を計算し、ヒープ参照を取り得る `VReg` の定義、分岐、呼び出し、および返却に対して過不足なく `Dup` と `Drop` を配置する。

対象とする `VReg` の型は `ValType::HeapPtr`、`ValType::Bytes`、`ValType::HostOpaque`、および `ValType::Unknown` とする。
`ValType::Scalar`、`ValType::Float64`、`ValType::Simd128`、`ValType::Simd256` の raw 型と、タグ付き即値である `ValType::SmallInt` は対象から除外する。

不死化および既存最適化との整合を保つため、次の 3 点を静的ルールとして組み込む。

- **不死セルの除外**: `SsaInst::MakeImmortal` の対象 `obj` およびその `Copy` 伝播先を `immortal` 集合として記録し、`Dup` と `Drop` の発行対象から除外する。
- **再利用消費の追跡**: `SsaInst::DropReuse { src, .. }` および `guaranteed_unique == true` の `SsaInst::AllocReuse { token, .. }` は対象レジスタの所有権を消費する命令として扱い、同一制御フローパス上で消費後の重複 `Drop` を抑止する。
- **局所割当との連携**: 後段の `analyze_local_allocs`（`src/lib.rs:893`）が `is_local == true` の `AllocCon` に対する `Dup` と `Drop` を削除する既存処理（`src/mssa.rs:7675-7680`）を維持し、スタック確保されたセルに不要な RC 呼び出しを残さない。

公開関数（`is_pub && name != "main"`）の `ValType::Bytes` 引数について従来 `insert_pub_bytes_param_rc` が担っていた所有権管理（呼び出し元から所有権を受け取る引数や借用されない末尾呼び出しでの解放）も、この汎用パスへ統合する。

### 2. `__mimoid_drop` における `TAG_CLOSURE` と `TAG_TRAMP_MORE` のキャプチャ解放

`src/native/aarch64.rs`、`src/native/x86_64.rs`、および `src/wasm.rs` の `__mimoid_drop` において、`TAG_CLOSURE` と `TAG_TRAMP_MORE` に対して子要素走査をスキップして `do_free` へ直行する分岐を廃止する。
代わりに、ヘッダ `[ptr + 8]` から `cap_count`（`u32`）を読み出し、`cap_count > 0` の場合は `i = 0` から `cap_count - 1` まで `[ptr + 24 + i * 8]`（`i64`）を順に `__mimoid_drop`（Wasm では `drop_fn_idx`）へ渡して再帰解放した後に本体を解放する。

クロージャのキャプチャ配列は `verify_uniform_representation`（`src/mssa.rs:6736-6740`）により raw 型を含まないことが保証されている。
`SmallInt` 等の奇数タグ値がキャプチャに含まれても、`__mimoid_drop` 先頭のポインタガード（`ptr <= 0xFFF` および `(ptr & 7) != 0` の早期リターン）により安全に無視されるため、キャプチャ専用の型マスクを持たずに `cap_count` 分の走査で健全に解放できる。

### 3. `StaticLib` と `Wasm` での `__mimoid_heap_in_use() == 0` 回帰テスト

`StaticLib`（ホストネイティブ）と `Wasm`（`wasm32-unknown-unknown`）の双方で `__mimoid_heap_in_use()` を検証する統合テストを追加する。
再利用されない中間リスト構築と消費、ローカル `BytesNew` の生成と破棄、キャプチャ付き `MakeClosure` の生成と破棄、非インライン高階呼び出し、およびトランポリン経由のバウンスを含む複合ワークロードを実行し、実行後の `__mimoid_heap_in_use() == 0` を確かめる。

## 実装しないこと

- 既存 `EmitKind::Exe`（バンプアロケータ）におけるヒープ解放の追加（`as_exe == true` はプロセス終了まで解放しない既存仕様を維持する）。
- 関数境界を跨ぐ借用推論の全面刷新（既存の `borrowed_params` 情報と `pub` 境界契約を前提として汎用パスを適用する）。
- `MakeClosure` のレイアウト変更によるキャプチャ専用ビットマスクの追加（Uniform boxing 契約とポインタガードで安全に処理できるため）。

## 型とデータ構造

新規の SSA 命令バリアントは追加せず、既存の `SsaInst`（`src/mssa.rs:161-235`）とクロージャのヒープレイアウトを使用する。
クロージャ（`TAG_CLOSURE`）およびトランポリン継続（`TAG_TRAMP_MORE`）の 8 バイト境界レイアウトは次のとおりである。

```text
+0x00 (4B): rc (i32)
+0x04 (4B): tag (TAG_CLOSURE | TAG_TRAMP_MORE)
+0x08 (4B): cap_count (u32)
+0x0C (4B): total_arity (u32)
+0x10 (4B): fn_id (u32)
+0x14 (4B): step_fn_id (i32)
+0x18 + i*8 (8B * cap_count): captures[i] (boxed / uniform value)
```

`OptimizationStats` の `rc_drops_emitted` には汎用パスが発行した `SsaInst::Drop` の件数を計上し、統計出力から解放挿入数を観測可能にする。

## 不変条件

- `I1`: 再利用されない `AllocCon`、`BytesNew`、`StrLit`、`MakeClosure`、および `AllocThunk` で生成されたヒープ値は、関数内のすべての到達パスにおいて最終使用後に `Drop`、返却、または他オブジェクトへの所有権移譲のいずれかがちょうど 1 回対応する。
- `I2`: `MakeImmortal` されたレジスタ、`is_local == true` の `AllocCon`、および `DropReuse` または `guaranteed_unique == true` の `AllocReuse` で消費済みのレジスタに対しては、消費後の重複 `Drop` を発行しない。
- `I3`: `TAG_CLOSURE` および `TAG_TRAMP_MORE` の `rc` が `1` から `0` へ減算されたとき、`[ptr + 8]` の `cap_count` 個の捕捉要素 `[ptr + 24 + i * 8]` がすべて再帰的に `__mimoid_drop` された後に本体が解放される。
- `I4`: `StaticLib` および `Wasm` で中間リスト、ローカル `BytesNew`、捕捉付きクロージャ、および非インライン高階呼び出しを含むワークロードを実行したとき、終了後の `__mimoid_heap_in_use()` は `0` である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `cap_count == 0` の空クロージャおよび空リスト `Nil` | キャプチャ走査ループに入らず本体のみ解放され、`__mimoid_heap_in_use() == 0` となる | I3, I4 |
| `SPair` 1 個を捕捉した `MakeClosure` とローカル `BytesNew(10)` 1 回 | 捕捉値と本体、および一時バイト列がすべて解放され、`__mimoid_heap_in_use() == 0` となる | I1, I3, I4 |
| `Case` の片側分岐でのみ使用され他方では使われないヒープ値 | 未使用分岐の先頭で `Drop` が発行され、両パスで過不足なく解放される | I1 |
| `MakeImmortal` された自己参照セル、または `guaranteed_unique == true` で再利用済みのセル | 重複 `Drop` が発行されず二重解放や不死セル破壊が起きない | I2 |
| 100 要素 `Cons` リスト構築と非インライン高階畳み込みの実行 | `StaticLib` と `Wasm` の双方で実行後の `__mimoid_heap_in_use() == 0` となる | I1, I3, I4 |

## 受けいれ条件

- `A1`: `src/mssa.rs` に汎用 Perceus `Dup` および `Drop` 挿入パスを実装し、`is_local` 除外、`MakeImmortal` 除外、および `DropReuse` / `AllocReuse` 消費追跡を満たすこと。
- `A2`: `src/native/aarch64.rs`、`src/native/x86_64.rs`、および `src/wasm.rs` の `__mimoid_drop` で `TAG_CLOSURE` と `TAG_TRAMP_MORE` の `cap_count` 分のキャプチャ解放を実装すること。
- `A3`: 新規テストファイル `tests/perceus_heap_leak_adr0104.rs` に `adr0104_i1_` から `adr0104_i4_` のテストを追加し、`StaticLib` と `Wasm` の双方で全件通過すること。
- `A4`: 既存の全テスト、`cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`docs/specifications.md` の更新、および `adr-guard` 検査が通過すること。

## テスト設計

- **TDD 手順**: 実装前に `tests/perceus_heap_leak_adr0104.rs` へ `adr0104_i1_` から `adr0104_i4_` を追加し、現行実装で `__mimoid_heap_in_use() != 0` により失敗することを先に確認する。
- **検証項目**:
  - `adr0104_i1_unused_heap_values_drop_on_all_paths`: `mSSA` IR 上で非再利用 `AllocCon`、`BytesNew`、`MakeClosure` に対する `SsaInst::Drop` 発行と、片側分岐未使用時の `Drop` 配置を検証する。
  - `adr0104_i2_immortal_local_and_reused_skip_duplicate_drop`: `MakeImmortal`、`is_local == true`、および `guaranteed_unique == true` の `AllocReuse` 後に重複 `Drop` が生成されないことを検証する。
  - `adr0104_i3_closure_and_trampoline_drop_frees_captures`: `StaticLib` と `Wasm` で `TAG_CLOSURE`（`cap_count == 0` および `cap_count > 0`、`SmallInt` 混在含む）と `TAG_TRAMP_MORE` を破棄し、捕捉領域を含めて `__mimoid_heap_in_use() == 0` となることを検証する。
  - `adr0104_i4_end_to_end_heap_in_use_zero`: 100 要素リスト構築消費、ローカル `BytesNew`、非インライン高階呼び出しを組み合わせたモジュールを `StaticLib` と `Wasm` で実行し、`__mimoid_heap_in_use() == 0` を検証する。

## トレードオフ

- 汎用 Perceus パスを `lower_trampolines` より前に配置することで、トランポリン化前の単純な制御フロー上で生存解析と借用解析を行える一方、`lower_trampolines` が新たに生成するバウンスラッパー内の `Drop` は引き続き `lower_trampolines` 側の責任として残る。
- クロージャのキャプチャ走査で専用の型ビットマスクを持たず `cap_count` 分すべてを `__mimoid_drop` へ渡す設計は、ヘッダサイズと生成コード量を増やさない利点がある反面、Uniform boxing 契約とポインタガード（`ptr <= 0xFFF` および 8 バイトアライメント検査）が将来にわたって維持されることを前提とする。

## 参考文献

- [mimoid 生成コードにおけるメモリリークの調査（Emet 報告の原因特定と実測）](../research/2026-12-17-memory-leak-survey.md)
- [ADR 0009: 循環 LetThunk、テール保持 FBIP 再利用、および Perceus 参照カウント解放](0009-cyclic-letthunk-and-perceus-drop.md)
- [ADR 0092: `mSSA` における Perceus 一意性インプレース更新、非脱出局所割当、および Wasm フリーリスト回収](0092-mssa-perceus-uniqueness-and-local-alloc.md)
- Reinking, A., Xie, N., de Moura, L., & Leijen, D. (2021). Perceus: Garbage Free Reference Counting with Reuse. *PLDI 2021*.
