# ADR 0030: `mSSA` デッドコード除去、不変式再結合、未使用ブロック引数削減、AArch64 定数非物質化、および `ValType` 継承改善

Status: accepted

## 文脈

[ADR 0027](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md) によって AArch64 の条件分岐融合と小即値演算が導入されたにもかかわらず、ベースライン計測（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）では `sum_loop` の最適化版命令数（`25` 命令）が `--no-opt` 版（`21` 命令）より逆に多くなる逆転現象や、`licm_loop` で `9` 本の呼び出し先保存レジスタを退避する問題が確認された。
さらに IR 統計上も、`--no-opt` 時（`unknown_vregs = 96`）に比べて最適化有効時に `unknown_vregs = 137`（全仮想レジスタの `23.5%`）へ増加し、`rc_scalar_skipped = 0` にとどまっている。

本 ADR は、`mSSA` の純粋性を活かしたデッドコード除去（DCE）、不変式再結合、未使用ループブロック引数の除去、AArch64 レジスタ割り付けでの即値吸収定数除外、および `ValType` 伝播と未参照レジスタ整理を統合的に導入し、数値ループの実行性能と型精度を同時に引き上げる。

## 調査した事項

現行コードベース（`main` `d3ac8e3`）の `mSSA` 最適化と AArch64 逆アセンブリを調査し、以下の 4 点を一次事実として確認した。

1. **DCE 欠如と即値吸収済み定数のレジスタ退避（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs#L3186-L3244)、[src/native/mod.rs](../../src/native/mod.rs#L196-L255)）**: `cse_ssa`（[src/mssa.rs](../../src/mssa.rs#L2618-L2664)）は冗長命令を置換するのみで、結果が未参照となった `vreg` やブロック終端の即値（`cbnz` や `sub #1`）へ吸収された `ConstInt(0)` と `ConstInt(1)` を削除しない。また `allocate_linear_scan` はそれら定数にも物理レジスタを割り当てるため、逆アセンブリ `_sum_loop` ではループ内で一度も読まれない `x19` と `x20` のためにスタック確保と退避復元コードが出力されている。
2. **`licm_loop` の式再結合と不変ブロック引数（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md) の `mSSA` ダンプ解析）**: `licm_loop` はループ前ブロック `bb0` へ `v16`、`v22`、および `v26` の各部分式を持ち上げたが、`acc + v16 - v22 + v26` を `v_inv = v16 - v22 + v26` へ再結合する規則が無いため、ループ内に `3` 本の算術命令（`Add`、`Sub`、`Add`）と `3` 本のループ跨ぎライブレジスタが残っている。さらに、`bb1(v4, v5, v6, v7)` の `v5` と `v6` はループ内で未参照のまま終端 `Br` から `v1` と `v2` が毎回渡されており、無用なコピー命令を生んでいる。
3. **`infer_vreg_types` の死レジスタ残存と型伝播上限（[src/mssa.rs](../../src/mssa.rs#L3379-L3417)、[src/mssa.rs](../../src/mssa.rs#L3606-L3625)）**: `infer_vreg_types` は `lower_trampolines` 末尾（`3379` 行）でも既に呼ばれている。しかし `3398-3406` 行が `func.vreg_types` 配列全体を無条件に数えるため、`cse_ssa` 後に命令が消えた死んだ `vreg`（`licm_loop` の `v25:Unknown` 等）が初期値 `ValType::Unknown` のまま `unknown_vregs` へ計上されている。また `SsaInst::LoadField`（`3615-3622` 行）が既存の `vreg_types` しか参照しないため、`lower_trampolines` で新設された取り出し先レジスタや、`ApplyClosure` / `ApplyClosureStep`（`3623-3624` 行）の結果および一部関数間呼び出しが `Unknown` のまま残る。
4. **`mk_tree__direct` と `inc_tree__direct` の `Unknown` 残存（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md) 計測 2）**: `workloads.json`（`opt`）では `mk_tree__direct`（`7`）、`inc_tree__direct`（`7`）、`non_tail_mix__direct`（`6`）に `Unknown` が集中しており、`Scalar` が確定した値への `Drop` / `Dup` 命令自体も `3409-3413` 行では集計するだけで削除されていない。

## 実装すること

### 1. `mSSA` デッドコード除去と未使用ブロック引数削減（[src/mssa.rs](../../src/mssa.rs)）

- 純粋命令（`ConstInt`、`ConstBool`、`ConstFloat`、`Copy`、`LoadTag`、`LoadField`、およびゼロ除算等のトラップを持たない `TotalPure` 相当の `BinOp` / `UnOp`）について、関数全体で使用回数 `0` の定義を反復削除するパス `dce_ssa` を `cse_ssa` の後に実行する。ただし `Call`、エフェクト、メモリ変更、および `Drop` や `Dup` 等は副作用があるため削除しない。
- 自己末尾ループ形状（`bb0 -> bb1`）および単一ループヘッダにおいて、ループバックエッジ `Br` がすべてのループ内側パスで常に同じブロック外定義レジスタをそのまま渡し直し、ループ内でも上書きされないブロック引数を検出し、パラメータリストと `Br` 引数から削って外側の元レジスタ直接参照へ書き換える。

### 2. 純粋整数 `BinOp` の不変式再結合と定数畳み込み（[src/mssa.rs](../../src/mssa.rs)）

- `licm_ssa` または `cse_ssa` に続けて、`TotalPure` な整数加算減算連鎖（`(acc + inv1) - inv2 + inv3` のような結合則と可換則が成り立つ 64 ビットラップ演算、`ValType::SmallInt` の多倍長経路を除く）について、ループ外へ移動済みの不変値や定数同士を先に結合する単純な再結合簡約を追加し、ループ本体内の不変算術チェーンを `1` 命令へまとめる。
- 併せて、`ConstInt` 同士の定数畳み込み漏れを整理する。

### 3. AArch64 即値吸収済み `ConstInt` の非物質化（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/mod.rs](../../src/native/mod.rs)）

- `collect_const_ints_and_uses` を拡張し、全用途が命令側の即値オペランド（`add_imm12`、`sub_imm12`、`cmp_imm12`、`cbz` と `cbnz` 融合、および比較即値展開等）で直接消費されて汎用レジスタ参照が `0` 回になる `ConstInt` 仮想レジスタの集合を求める。
- `allocate_linear_scan` への設定または生存区間構築時に、それら即値吸収済み `ConstInt` を割り付け対象から除外し、`ConstInt` 地点での `mov` 発行と不要な呼び出し先保存レジスタ退避を無くす。なお、本 ADR では AArch64 バックエンドのみを対象とし、`x86_64` の変更は含めない。

### 4. `ValType` 伝播改善と未使用 `vreg` 除外およびスカラー RC 除去（[src/mssa.rs](../../src/mssa.rs)）

- `lower_trampolines` でパック生成と取り出しを行う際、`TAG_TRAMP_PACK` や `TAG_TRAMP_DONE` の `LoadField` 受け取り側へ元の引数型と戻り値型を引き継ぎ、さらに `infer_vreg_types` 側で関数間固定点ループによる `Call` 戻り値と引数の型伝播を行う。
- `dce_ssa` 後および集計時に、命令にもパラメータにも出現しない死んだ仮想レジスタ（`v25` 等）を `unknown_vregs` 統計から除外し、かつ `ValType::Scalar` と確定したレジスタへの冗長な `Dup` と `Drop` 命令を削除しつつ `rc_scalar_skipped` を計上する。

## 実装しないこと

- 任意位置への一般的なレジスタ合流（Coalescing）やグラフ彩色レジスタ割り付けへの全面置換。
- `x86_64` バックエンドの即値非物質化。
- Wasm 側の全関数サイズ削減および `AbiManifest` 剪定（[ADR 0029](0029-reachable-abi-manifest-ctors.md) で扱う）。
- CPS トランポリン生成方式そのもののフレーム統合（将来の独立した ADR で扱う）。

## 不変条件

- I1: `dce_ssa` と未使用ブロック引数削減は副作用を持つ命令（`Call`、`ApplyClosure`、`AllocCon`、`Dup`、`Drop`、例外とホストエフェクト、ミュータブル操作）を一切削除せず、全既存テストの意味論と最終戻り値を保存する。
- I2: 定数と不変式の再結合は `ValType::SmallInt` や浮動小数点 `Float64`（丸め順序非結合）へは適用せず、64 ビット整数ラップ演算でのオーバーフロー挙動を `--no-opt` 時と完全に一致させる。
- I3: 即値吸収済み `ConstInt` を AArch64 レジスタ割り付けから除外した後も、その即値を使用するフォールバック命令や `CondBr` 以外の通常参照が残る場合には通常通り物理レジスタまたはスピルへ割り付けられ、誤コードを生成しない。
- I4: `workloads.json`（`opt`）に対する `unknown_vregs` がベースラインの `137` 未満（`< 137`）に減少し、さらに AArch64 `.text` の `_sum_loop` 総命令数が `21` 以下、`_licm_loop` の退避レジスタ本数が `9` 本未満かつループ内整数算術命令が `2` 個（`sub` 1 個と `add` 1 個）になる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 即値吸収のみで使われる `ConstInt` と複数箇所でレジスタ参照もされる `ConstInt` を含む関数 | 前者のみ `mov` と物理レジスタ確保が消え、後者は正しくレジスタ値が維持される | I1, I3 |
| 64 ビット符号付き境界（`i64::MAX`, `i64::MIN`）を含む結合算術と `Float64` 加算ループ | 64 ビット整数はラップ結果が `--no-opt` と一致し、`Float64` 加算は再結合されない | I2 |
| CSE 後に未参照となった `vreg` と自己末尾ループ内の不変引数 | DCE 後に未参照命令と未参照ブロック引数が `mSSA` ダンプから消える | I1, I4 |
| `workloads.json`（`sum_loop`、`licm_loop`、および全体） | `_sum_loop` 命令数 `<= 21`、`_licm_loop` 退避レジスタ `< 9` 本かつループ内算術 `2` 命令、`unknown_vregs < 137` | I4 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` の対象テストがすべてパスする。
- A2: 新設テスト `tests/mssa_dce_reassoc_and_valtype_adr0030.rs` が I1 から I4 と全境界入力を自動検証する。
- A3: `sh scripts/run-benchmarks.sh` および `otool -tV` の実測で、Native `sum_loop` と `licm_loop` の時間および `unknown_vregs` 数がベースライン（[調査報告](../research/ir-optimization-size-and-compile-speed-baseline.md)）より改善していることを手動確認する。

## テスト設計

- 統合テスト `tests/mssa_dce_reassoc_and_valtype_adr0030.rs` を実装前に失敗させてから実装する。テスト名は以下とする。
  - `adr0030_i1_dce_and_invariant_block_arg_removal_preserve_side_effects`
  - `adr0030_i2_int64_reassociation_preserves_wrapping_and_skips_float64`
  - `adr0030_i3_aarch64_absorbed_constint_skips_materialization_safely`
  - `adr0030_i4_workloads_reduce_sum_licm_insns_and_unknown_vregs`
- 手動確認（A3）: 実装後に `sh scripts/run-benchmarks.sh` と `otool -tV` を用いて `_sum_loop` と `_licm_loop` の命令列および `sum_loop` と `licm_loop` 実行時間の改善を記録する。

## トレードオフ

- `dce_ssa` と型再推論によるコンパイル時間増が懸念されるが、対象走査は関数単位の線形探索に収まるため、大規模入力でも数ミリ秒未満の増加にとどまり、生成コード削減によるレジスタ割り付けと出力短縮で相殺できる見込みが高い。
- また、再結合対象を整数ラップ算術に限定して `Float64` や `SmallInt` を除外し、浮動小数点の結合則違反と任意精度整数ディスパッチの意味論変化を確実に防ぐ。

## 参考文献

- [ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)
- [ADR 0006: 回帰ベンチマーク基盤と mSSA 値種別（ValType）の導入](0006-benchmark-harness-and-mssa-valtype.md)
- [ADR 0007: ネイティブ（AArch64 と x86_64）リニアスキャンレジスタ割り付け](0007-native-linear-scan-regalloc.md)
- [ADR 0008: 小関数インライン展開、条件付きサンク沈降、および純粋性に基づく投機的 LICM と CSE](0008-inlining-thunk-sinking-and-ssa-licm-cse.md)
- [ADR 0027: 実行時ディスパッチ・分岐コード生成・Wasm アロケータ・CLI ダンプ抑止による高速化](0027-runtime-dispatch-codegen-and-compiler-fastpaths.md)
