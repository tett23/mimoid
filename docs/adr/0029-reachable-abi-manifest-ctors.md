# ADR 0029: `AbiManifest` における到達可能コンストラクタの選別によるバイナリサイズ削減

Status: accepted

## 文脈

[ADR 0018](0018-host-effects-metering-and-embed-abi.md) で導入された `AbiManifest`（および Wasm カスタムセクション `mimoid.abi.v1`）は、組み込みホストが公開関数のシグネチャと ADT コンストラクタのレイアウトを機械可読に参照するためのメタデータである。
しかし、実測調査（[ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)）により、Emet ワークロード等では実際に使用していない `339` 個の標準組み込みコンストラクタまで毎回すべて出力され、小規模バイナリで `30%` から `53%` 以上の肥大化を招いていることが判明した。

本 ADR は、`AbiManifest::from_ssa` が記録する `ctors` をモジュール内で実際に到達可能なデータコンストラクタに限定し、外部契約を保ったままバイナリサイズを削減する方針と不変条件を定める。

## 調査した事項

現行コードベース（`main` `d3ac8e3`）の `ctors` 伝播経路と既存テストを調査し、以下の 4 点を一次事実として確認した。

1. **組み込みコンストラクタ全件の事前注入（[src/emet/lower.rs](../../src/emet/lower.rs#L116-L175)、[src/emet/builtins.rs](../../src/emet/builtins.rs#L6-L45)）**: `lower_module_to_frontend_core` は `emet_ctors()` により数百個の標準組み込みコンストラクタ（`Text`、`Ruby` 等）を初期 `ctx.ctors` に登録し、ユーザー定義の `Decl::Data` を追加した結果をそのまま `FrontendCoreModule.ctors` へ格納する。
2. **`AbiManifest::from_ssa` の無条件全出力（[src/lib.rs](../../src/lib.rs#L261-L286)、[src/wasm.rs](../../src/wasm.rs#L955-L961)）**: `AbiManifest::from_ssa` は `ssa.ctors` の全要素を走査して `AbiCtorSig` を生成しており、`workloads.json`（ユーザー独自コンストラクタは `Leaf`、`Node`、`INil`、および `ICons` の `4` 個のみ）に対しても `abi_ctors = 343`（カスタムセクション `6,095` B、Wasm 全体 `19,204` B の `31.7%`）を書き出していた。1 関数のみの分岐 50 段テスト `big_50` でも Wasm `11,013` B 中 `5,886` B（`53.4%`）が同セクションであった。
3. **`SsaInst::AllocCon` にはコンストラクタ名が無い（[src/mcore.rs](../../src/mcore.rs#L147-L151)、[src/mcore.rs](../../src/mcore.rs#L215-L220)、`src/mssa.rs`）**: `mSSA` へ低下した後の `SsaInst::AllocCon` 命令は数値 `tag` しか保持しないため、`Leaf`（`tag=0`）と `Nothing`（`tag=0`）のような別型の同タグを `SsaProgram` 単独から名前で区別できない。一方、`optimize_core_program` 完了時点の到達可能 `CoreProgram` には `CoreExpr::MakeCon { ctor_name, .. }` と `CoreAlt { ctor_name, .. }` として正確なコンストラクタ名が保持されている。
4. **既存テストにおける `AbiManifest.ctors` の期待範囲（[tests/host_effects_metering_and_embed_abi_adr0018.rs](../../tests/host_effects_metering_and_embed_abi_adr0018.rs#L795-L797)）**: 既定の統合テストを確認したところ、`AbiManifest.ctors` に未使用の組み込みコンストラクタ全件が含まれることを前提とするテストは存在しない（`adr0018` は `mimoid.abi.v1` の往復復号と `w_out.abi` の一致を検証しており、`tests/frontend_core_ir_adr0011.rs` と `tests/benchmark_and_valtype_adr0006.rs` は `CoreProgram.ctors` 側のみ検査している）。

## 実装すること

### 1. 到達可能コンストラクタ名の収集（[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)）

- `optimize_core_program`（[src/mcore.rs](../../src/mcore.rs#L326-L343)）完了後の到達可能 `CoreProgram` を走査し、残存関数本体の中で `CoreExpr::MakeCon` の `ctor_name` または `CoreAlt` の `ctor_name` として参照されたコンストラクタ名集合（ただしランタイム内部の `__TrampEnv` は除外）を収集する。
- さらに、既存 `CtorInfo` や `FrontendCoreModule` のバイナリ形式を変えずに扱うため、`lower_module_to_frontend_core` が注入する `emet_ctors()` 由来の名前と、残存コード内で参照された名前とを切り分け、後者（`MakeCon` または `Case` で実際に到達参照されたコンストラクタ名）を `SsaProgram` の `reachable_ctors: Option<BTreeSet<String>>` へ保持する。
- なお、他言語 `FrontendCoreModule` から `MCOR` 経由で直接渡されたモジュールについても同じく `CoreProgram` 上の到達可能コンストラクタ名だけを `reachable_ctors` へ集める。

### 2. `AbiManifest::from_ssa` での選別出力（[src/lib.rs](../../src/lib.rs#L261-L317)）

- `AbiManifest::from_ssa(ssa)` は、`ssa.reachable_ctors` が `Some(set)` のとき `set` に含まれるコンストラクタ（かつ `ssa.ctors` に登録済みで、`__TrampEnv` 等のランタイム内部名でないもの）だけを `AbiManifest.ctors` に書き出す。
- ホスト側が `AbiManifest::from_custom_section_bytes`（[src/lib.rs](../../src/lib.rs#L375)）で復号するフォーマット（マジック `MABI`、版番号 `1`）自体は一切変更せず、後方互換性を 100% 保つ。
- `ssa.ctors` 自体は `lower_to_ssa` のコンストラクタフィールド型参照および既存テスト互換のため従来どおり維持し、`AbiManifest` 生成時のみ選別する。

## 実装しないこと

- `mimoid.abi.v1` のバイナリフォーマット変更や、`CompileOptions::emit` によるカスタムセクション自体の完全削除。
- `emet_ctors()`（[src/emet/builtins.rs](../../src/emet/builtins.rs)）からの組み込み定義そのものの削除（Emet AST 低下時のパターンマッチや組み込み関数構築は引き続きそれを参照する）。
- `FrontendCtor` と `MCOR` バイナリフォーマットへの `Decl::Data` 型グループ名追加（未使用兄弟を網羅する仕組みは既存 `MCOR` 互換を優先して今回見送る）。

## 不変条件

- I1: 到達コード内で構築（`MakeCon`）またはパターンマッチ（`Case`）されるデータコンストラクタは、最適化の前後を問わず `AbiManifest.ctors` に必ず含まれる。
- I2: 到達コード内で一度も参照されない Emet 組み込みコンストラクタ（`emet_ctors()` 由来の未使用エントリ）は `AbiManifest.ctors` に含まれず、`workloads.json` に対して `abi.ctors.len() == 4`（`Leaf`、`Node`、`INil`、`ICons`）かつ `mimoid.abi.v1` サイズが `1,000` バイト未満になる。
- I3: ランタイム内部コンストラクタ（`__TrampEnv` 等）は `AbiManifest.ctors` に混入せず、かつ `AbiManifest::from_custom_section_bytes(&abi_sec) == Ok(out.abi)` がすべての生成 Wasm で成り立つ。
- I4: 既存の全 `HostEffect` 結合テスト、C ABI（[src/c_abi.rs](../../src/c_abi.rs#L221)）のカスタムセクションエクスポート、および Wasm 実行結果が一切変化しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| コンストラクタ不使用の最小 1 関数モジュール（`big_50` 相当） | `abi.ctors` が空（`0` 件）となり、`mimoid.abi.v1` が `300` バイト以下に縮小する | I2, I3 |
| `workloads.json`（`Tree` 2 種と `IList` 2 種を使用） | `abi.ctors` が `Leaf`、`Node`、`INil`、`ICons` の `4` 件のみとなり、`mimoid.abi.v1` が `1,000` B 未満で `MABI` 往復一致 | I1, I2, I3 |
| あるデータ型の一部のコンストラクタだけ構築し別コンストラクタで分岐する場合 | 到達コード内の `MakeCon` と `Case` 双方で参照されたコンストラクタ名が欠落せず記録される | I1 |
| ホスト経由で文字列や `List` をやり取りする `ADR 0018` モジュール | 実際に使った `Cons` や `Nil` 等の情報が維持され、既存ホスト往復テストがパスする | I1, I4 |

## 受けいれ条件

- A1: `cargo test --locked --all-targets`、`cargo test --locked --all-features --all-targets`、および `--no-default-features` テストがすべてパスする。
- A2: 新設テスト `tests/reachable_abi_ctors_adr0029.rs` が I1 から I4 を自動検証する。
- A3: `./target/release/mimoid compile benchmarks/workloads.json -o /tmp/w.wasm` の実測で、Wasm 総サイズがベースラインの `19,204` B から `14,000` B 以下へ縮小していることを手動確認する。

## テスト設計

- 統合テスト `tests/reachable_abi_ctors_adr0029.rs` を先に失敗する形で書いてから実装する。テスト名は以下とする。
  - `adr0029_i1_used_makecon_and_case_ctors_remain_in_abi_manifest`
  - `adr0029_i2_unused_emet_builtin_ctors_pruned_from_abi_and_shrinks_wasm`
  - `adr0029_i3_internal_tramp_ctors_excluded_and_mabi_roundtrips`
  - `adr0029_i4_existing_workloads_and_host_roundtrip_preserve_behavior`
- 手動確認（A3）: 実装後に `benchmarks/workloads.json` をコンパイルし、出力サイズと Wasm カスタムセクション長がベースラインから縮小したことを確かめる。

## トレードオフ

- モジュール内の到達関数から参照されない未使コンストラクタ（定義済みで未使用の `Decl::Data` 兄弟や未使用組み込みコンストラクタ）は `AbiManifest` から落ちる。そのため、ホスト側がモジュール内に存在しない別コンストラクタを外部生成して流し込む用途には非対応となる。
- しかし、ホスト境界はモジュールが扱う関数型とデータ型に閉じた往復が主であり、`MCOR` 互換を壊さずに最小モジュールの Wasm サイズを `30%` から `53%` 削減できる利点が上回る。

## 参考文献

- [ir-optimization-size-and-compile-speed-baseline.md](../research/ir-optimization-size-and-compile-speed-baseline.md)
- [ADR 0018: 外部ホストエフェクト境界、決定論的燃料計量、ライブラリ組み込み ABI、および多倍長整数と有理数の接続方針](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0022: 複数モジュールの MCore 静的リンクと 6 言語 E2E 実行基盤](0022-multi-module-linking-and-six-language-e2e.md)
