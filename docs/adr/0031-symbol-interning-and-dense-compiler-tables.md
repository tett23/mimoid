# ADR 0031: シンボル ID インターンと密配列化によるコンパイラ高速化

Status: accepted

## 文脈

`250x` 拡大ワークロード（`5,000` 入力関数、変換後 `11,754` 個の `mSSA` 関数）に対する計測（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）では、バックエンド合計 `186.91` ms のうち `mcore::optimize_core_program` が `103.61` ms（`55.4%`）を占めた。
さらにコンパイラ自身の CPU サンプリングでは、トップオブスタックが `_platform_memcmp`（`292` サンプル）と `malloc` や `free` 関連（`520` 超サンプル）に集中しており、特に `mcore::prune_unreachable_funcs`、`mcore::lower_algebraic_effects`、`mcore::simplify_core`、`mssa::infer_vreg_types`、および `BTreeMap<String, ...>` の挿入と破棄が上位を占有していた。

本 ADR は、外部クレート依存ゼロを維持したまま、コンパイラ内部ホットパスにおける `String` キーの二分木マップとセットを `u32` シンボル ID インターン表と密配列（`Vec`）または整数キー構造へ置き換える設計と不変条件を定める。

## 調査した事項

現行コードベース（`main` `d3ac8e3`）のコレクション利用状況を調査し、以下の 4 点を一次事実として確認した。

1. **String キー `BTreeMap` と `BTreeSet` の密集（`rg` 集計）**: `BTreeMap<String, _>` と `BTreeSet<String>` の出現箇所は [src/mcore.rs](../../src/mcore.rs) に `141` 箇所、[src/mssa.rs](../../src/mssa.rs) に `30` 箇所、[src/wasm.rs](../../src/wasm.rs) に `17` 箇所、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) に `7` 箇所、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) に `6` 箇所、[src/native/mod.rs](../../src/native/mod.rs) に `1` 箇所存在する。
2. **`prune_unreachable_funcs` の毎回木構築と再複製（[src/mcore.rs](../../src/mcore.rs#L345-L379)）**: `prune_unreachable_funcs` は `optimize_core_program` 内で最適化有効時に前後 `2` 回呼ばれ、毎回全関数の `f.name.clone()` から `BTreeMap<String, usize>` を構築し、式ツリー内で `Var`、`App`、または `Closure` ごとに文字列比較探索を行っている。
3. **`lower_algebraic_effects` と効果解析の文字列集合コピー（[src/mcore.rs](../../src/mcore.rs#L1014-L1035)）**: `lower_algebraic_effects` は式内のエフェクト不在時も含め、`program.funcs` 全要素に対して `f.name.clone()` を用いた `BTreeSet<String>` や `BTreeMap<String, BTreeSet<String>>` の構築と複製を繰り返している（`250x` プロファイルで `29` サンプル）。
4. **`infer_vreg_types` と `lower_trampolines` の関数名マップ（[src/mssa.rs](../../src/mssa.rs#L3382-L3391)、[src/mssa.rs](../../src/mssa.rs#L2826-L2851)）**: `infer_vreg_types` は `BTreeMap<String, ValType>` を、`lower_to_ssa` と `lower_trampolines` は `func_arities: BTreeMap<String, usize>`、`func_purities: BTreeMap<String, Purity>`、および `participants: BTreeSet<String>` を使用しており、呼び出し解決と破棄で多数のヒープ割り当てと `memcmp` を引き起こしている。

## 実装すること

### 1. 依存ゼロの `String` インターナおよび高速関数索引テーブルの実装（新規または `src/builtins.rs`）

- 外部クレートを使わずに、オープンアドレス法ハッシュ表（FNV-1a ハッシュテーブルと文字列アリーナ `Vec<String>`）で `String` と `u32` ID（以下 `SymId` と呼ぶ）を相互変換できる内部テーブル `SymTable` と整数インデックス配列 `Vec` およびビットセット `BitSet` を用意する。
- これにより、既知関数一覧に対する検索や到達性集合の判定を関数インデックス `0..funcs.len()` の $O(1)$ 添字アクセスへ置き換え、`memcmp` とノード単位のヒープ確保を排除する。

### 2. ホットパスの優先的密配列化と早期終了（[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)）

- **`prune_unreachable_funcs`**: 関数名文字列の比較二分木ではなくハッシュ索引表またはソート済みインデックス表を 1 度だけ構築して `collect_func_refs_iter` から照会し、`String::clone` をゼロにする。
- **`lower_algebraic_effects` と効果解析**: `CoreExpr::Perform` および `CoreExpr::Handle` を一切含まないモジュールでは、重い効果集合マップの構築を行わずに $O(1)$ で早期終了する高速パスを導入し、含まれる場合も関数名集合をビットセットと `SymId` で保持する。
- **`simplify_core`（[src/mcore.rs](../../src/mcore.rs#L7870-L8272)）のスコープ解決**: `SimplifyScope`（[src/mcore.rs](../../src/mcore.rs#L7118-L7126)）が保持する変数置換 `copy_subst`、整数制約 `facts`、および線形パターン追跡 `linear_scruts` について、`String` の毎回複製や分岐ごとの丸ごとマップ複製を抑え、共有参照構造または不変時の新規確保回避を導入する。
- **`mssa` の関数テーブル群**: `lower_to_ssa`、`cse_ssa`、`lower_trampolines`、および `infer_vreg_types` が共有する `func_arities`、`func_purities`、`zero_arity_funcs`、`func_ret_types`、および参加者判定を、関数インデックスまたは `SymTable` ベースの `Vec` テーブルへ置換する（`SsaProgram` や `CoreProgram` の公開フィールド型 `String` 自体は破壊変更しない）。
- **バックエンド関数解決（[src/wasm.rs](../../src/wasm.rs)、[src/native/](../../src/native)）**: 関数名からインデックスを引く表をソート済みスライス二分探索またはハッシュ索引へ置換し、`emit_wasm_with_flavor` と `emit_aarch64_program_with_options` の文字列探索負荷を下げる。

## 実装しないこと

- 公開 API 型（`CoreFunc.name: String`、`SsaFunc.name: String`、`FrontendExpr`、`OptimizationStats`）の文字列型自体の破壊的変更。
- `CompileOptions::default().emit_ir_dumps = true` の既定値変更（[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) との互換のためライブラリ利用側は `for_embedding()` を継続使用する）。
- 外部ハッシュクレート（`rustc-hash`、`ahash` 等）の導入（[Cargo.toml](../../Cargo.toml) の `[dependencies]` 空制約を維持する）。

## 不変条件

- I1: シンボル索引、ビットセット、`lower_algebraic_effects` の早期終了、およびスコープ高速化を適用した前後で、すべての入力モジュールに対し生成される `mCore`、`mSSA`、`AbiManifest`、`OptimizationStats`、および Wasm とネイティブの出力バイナリが完全に一致（バイト一致）する。
- I2: ハッシュ衝突（同一ハッシュ値を返す異なる複数関数名や 10,000 個超のシンボル登録）、1 文字名、空名前空間、または重複名チェックでも、異なる `SymId` の混同やパニックが一切起きない。
- I3: 非公開関数や公開関数の到達不能削除、`Handle` と `Perform` の存在有無混合モジュール、および多モジュールリンク（[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md)）の振る舞いが変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 空モジュール、`Handle` 無しモジュール、および `Handle` 有りモジュール混在 | 生成バイナリと `OptimizationStats` が既存実装とバイト一致し、`Handle` 無し時は効果解析が高速終了 | I1, I3 |
| ハッシュ衝突を起こしやすい接頭辞同一かつ多量の識別子（`fn_0`..`fn_5000` と明示衝突ペア） | 誤マッピングなく全識別子を正しく区別し、`prune_unreachable_funcs` と `mSSA` 索引が正常完了 | I2 |
| `workloads.json` の単体入力と 50 倍複製モジュール | 出力 `.wasm` と `.o` および `--dump-mssa` 文字列が既存実装とバイト一致 | I1 |
| 多モジュールリンク（[ADR 0022](0022-multi-module-linking-and-six-language-e2e.md)）およびファジング境界入力（[ADR 0026](0026-independent-coverage-fuzzing-and-input-hardening.md)） | 全回帰テストが変更なしでパスする | I3 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` の対象テストがすべてパスする。
- A2: 新設テスト `tests/symbol_interning_speed_adr0031.rs` が I1 から I3（生成バイナリ、IR ダンプ、`stats` の完全同一性、ハッシュ衝突境界、および効果混在境界）を自動検証する。
- A3: リリースビルドによるベンチマーク（`workloads.json` を 250 倍複製した 5,000 関数モジュールを `CompileOptions::for_embedding()` で計測するコマンドまたは小テスト）を実行し、`mcore::optimize_core_program` 時間とバックエンド `compile_frontend_core` 時間がベースライン（[調査報告](../research/ir-optimization-size-and-compile-speed-baseline.md) の `103.61` ms および `186.91` ms）より短縮していることを手動確認する。

## テスト設計

- 統合テスト `tests/symbol_interning_speed_adr0031.rs` を先に失敗する形で書いてから実装する。テスト名は以下とする。
  - `adr0031_i1_interned_tables_produce_byte_identical_wasm_and_obj`
  - `adr0031_i2_sym_table_handles_hash_collisions_and_dense_indices`
  - `adr0031_i3_effect_fastpath_and_prune_preserve_mixed_effect_semantics`
- 手動確認（A3）: 実装後に `benchmarks/workloads.json` を `250` 倍に展開した一時入力を作成し、`target/release/mimoid` または小測定プログラムを用いて経過時間の短縮および `/usr/bin/sample` 上の `_platform_memcmp` 割合減少を確認する。

## トレードオフ

- 公開 IR 型（`CoreProgram` や `SsaProgram`）の識別子を丸ごと `SymId` へ書き換えない範囲に限定することで、既存テストおよび言語フロントエンドとの互換性を一切壊さずに済む。その反面、文字列自体が IR に残る分の複製は一部残るため、まず計算量と確保回数の支配層（環境探索、到達性解析、効果解析、およびバックエンド解決表）から順に移行する。
- 依存ゼロ制約のため自作の線形プローブハッシュ表を持つことになるが、50 行前後の単純構造であり単体テストで衝突境界を容易に検証できる。

## 参考文献

- [ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)
- [ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤](0022-multi-module-linking-and-six-language-e2e.md)
- [ADR 0026: 独立ファジングクレート（`fuzz/`）によるカバレッジ駆動ファジングと入力検証ハードニング](0026-independent-coverage-fuzzing-and-input-hardening.md)
- [ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)
