# ADR 0017: TailResumptive ハンドラの余剰引数整合、ネイティブ実行権限付与、および Emet ショーケース修復

Status: accepted-pending

## 文脈

[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) および [ADR 0016](0016-binary-mcore-ir-and-crate-api.md) の導入後、`scripts/test-compiler-build.sh` と `scripts/test-emet-poc.sh` により [examples/showcase.emet](../../examples/showcase.emet) をコンパイルしたところ、`state_prog`（`handle (perform State.get () + 10) with { get -> resume 32 }`）が `mimoid: compile error: unhandled algebraic effect operation 'get'` で失敗することを確認した。
また、同じ [examples/showcase.emet](../../examples/showcase.emet) の `choice_prog` は [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) が明示的エラー対象としたマルチショット継続（2 回 `resume`）のままで残っていた。

さらに、外部から渡した `MCOR` バイナリを `--target aarch64-apple-darwin --emit exe`（`--linker internal`）で生成して直接起動しようとすると、出力ファイルに Unix 実行権限（`0o755`）が付与されず実行に失敗する問題も確認した。

したがって本 ADR では、Emet フロントエンドおよび他言語フロントエンドが出力する 0 引数操作の `()`（`UnitLit` 1 引数）呼び出しを `TailResumptive` 経路でも一貫して展開できるようにし、ネイティブ実行ファイルの実行権限付与およびショーケース統合スクリプトの正常化を定める。

## 調査した事項

現行 `main`（`9637dd0`）のソースコードとスクリプトを調査し、次の 4 点を一次事実として確かめた。

- [src/mcore.rs](../../src/mcore.rs)（2140–2162 行）の `inline_tail_resumptive` は `&& h.params.len() == args.len()` と厳密比較を行うため、`perform State.get ()`（`args = [UnitLit]`、要素数 `1`）に対して `get -> resume 32`（`h.params = []`、要素数 `0`）が一致せず、`Perform` が展開されずに [src/mssa.rs](../../src/mssa.rs)（1174 行）の未処理エラーとなる。
- 一方、[src/mcore.rs](../../src/mcore.rs)（2455–2490 行）の `bind_handler_params` は `args` が `params` より多い場合に余剰実引数を `__unused_harg` 束縛として評価維持のうえ吸収しており、同じく [src/mcore.rs](../../src/mcore.rs)（1954–1958 行）の `lift_tr_evidence_closure` も `h.params.is_empty()` をダミー 1 引数 `__ev_unit` として扱っている。ただし、`rewrite_tr_evidence`（1861–1871 行）は `args.len() > 1` かつ `h.params.is_empty()` や `h.params.len() < args.len()` への一般整合を持たない。
- [examples/showcase.emet](../../examples/showcase.emet)（50–68 行）、[scripts/test-compiler-build.sh](../../scripts/test-compiler-build.sh)（16–48 行）、および [scripts/test-emet-poc.sh](../../scripts/test-emet-poc.sh)（12–36 行）では、`state_prog = 42`、`choice_prog = 30`、`main = 89` を期待しているが、`choice_prog` が [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) 非対応の 2 回 `resume`（`resume True + resume False`）のまま残っていた。
- [src/main.rs](../../src/main.rs)（525–531 行）では `LinkerMode::Internal` 時に `fs::write(&out_path, &compiled.artifact)` のみを行っており、`EmitKind::Auto` または `EmitKind::Exe` でネイティブ実行ファイルを生成しても Unix 実行ビット（`0o755`）が付かない。

## 実装すること

### 1. `TailResumptive` インライン展開と証拠渡しの余剰実引数整合（[src/mcore.rs](../../src/mcore.rs)）

- `inline_tail_resumptive` に `fresh: &mut usize` を追加し、一致条件を `h.params.len() <= args.len()` に統一する。
- 先頭 `h.params.len()` 個の実引数を `h.params` へ束縛し、残る余剰実引数（`args[h.params.len()..]`、たとえば `perform State.get ()` の `UnitLit` 等）は左から右の評価順を保ったまま未使用変数 `__tr_unused_{id}` の `CoreExpr::Let`（`Purity::TotalPure`）として内側へ包む。純粋な `UnitLit` は後段の死滅束縛除去によって消滅し、副作用を伴う式は評価順序が保たれる。
- `lift_tr_evidence_closure` と `rewrite_tr_evidence` でも、`args.len() >= h.params.len()` の関係を満たす呼び出しに対して不足なくアリティ整合（`h.params.is_empty()` 時は `args` が 0 個なら `UnitLit` を補い、`args` が 1 個以上なら余剰要素を評価保持して 1 引数または正規形へ合わせる、あるいは `h.params.len() < args.len()` なら余剰実引数を呼び出し前 `Let` 束縛へ逃がす）を適用する。

### 2. ネイティブ `--emit exe` 出力への Unix 実行権限付与（[src/main.rs](../../src/main.rs)）

- `LinkerMode::Internal` かつネイティブターゲット（`Aarch64AppleDarwin`、`Aarch64UnknownLinuxGnu`、`X86_64UnknownLinuxGnu`、`X86_64UnknownLinuxMusl`）かつ `effective_opts.emit` が `EmitKind::Auto` または `EmitKind::Exe` の場合、出力ファイル書き込み成功後に `#[cfg(unix)]` で実行権限（モード `0o755`）を設定する。
- `EmitKind::Obj` および `wasm32-*` ターゲットに対しては権限変更を行わない。

### 3. [examples/showcase.emet](../../examples/showcase.emet) の単一ショット継続整合と検証復元

- [examples/showcase.emet](../../examples/showcase.emet) の `choice_prog` を、[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) の単一ショット `GeneralCont` と条件分岐の実証になる `handle (perform Choice.flip () ? 10 : 20) with { flip -> 10 + resume False }` へ更新する。これにより `choice_prog() = 30` と `main() = 89` の期待値が保たれ、`scripts/test-compiler-build.sh` と `scripts/test-emet-poc.sh` がそのまま通過する。

## 実装しないこと

- 同一ハンドラ内で 2 回以上 `Resume` するマルチショット継続の実装（[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) の禁止と `adr0012_i3` を維持する）。
- `h.params.len() > args.len()`（ハンドラの仮引数に対して実引数が不足している場合）の暗黙補完。

## 不変条件

- I1: `TailResumptive` ハンドラに対し、`Perform { op, args }` が `h.params.len() <= args.len()`（とくに `h.params = []` かつ `args = [UnitLit]` の `perform Op ()`、および `args.len() == 2` の余剰引数付き）を満たす場合、同一関数内および越境 `Handle` の双方が `unhandled algebraic effect operation` にならず期待値を返し、`h.params.len() > args.len()`（実引数不足）のときは展開しない。
- I2: [examples/showcase.emet](../../examples/showcase.emet) は Emet 1 段コンパイル、ネイティブ `emetc`、`mimoid.wasm` 経由 `--wasm-compiler`、および `MCOR` バイナリ 2 段パイプラインの全経路でコンパイル成功し、Node.js 上で `main() = 89`、`state_prog() = 42`、`choice_prog() = 30`、`is_even(100000) = 1`、`sum_down(100000, 0) = 5000050000` を返す。
- I3: `--linker internal` で生成したホストネイティブ向け `EmitKind::Auto` および `EmitKind::Exe` 出力は Unix 上で実行権限ビット（`mode & 0o111 != 0`）を持ち、直接起動して終了コード `0` および正答を返す一方、`--emit obj` と `wasm32-*` には実行権限ビットを付けない。
- I4: [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) I3（同一ハンドラ内 2 回以上の `Resume` と未捕捉トップレベル `Perform` のエラー）および既存の全テストが回帰なく通過する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `h.params = []` と `perform Get ()`（`args = [UnitLit]`）の同一関数内と越境 `Handle` | 未処理エラーにならず展開され、Wasm とネイティブ実行で期待値を返す | I1 |
| `h.params = [x]` と `perform Op (10, side_effect)`（`args.len() = 2`）および不足 `args = []` | 前者は `x = 10` かつ `side_effect` 評価保持で成功し、後者は展開せず拒否される | I1 |
| [examples/showcase.emet](../../examples/showcase.emet) の 1 段、`MCOR` バイナリ 2 段、および `emetc`（ネイティブと WASI） | 全経路の出力が一致し、Node.js 実機実行の 6 検査すべてが通過する | I2 |
| `mimoid compile`（`aarch64-apple-darwin` `--emit exe`/`auto` と `--emit obj` と `wasm32`） | `exe`/`auto` は `mode & 0o111 != 0` かつ直接起動でき、`obj` と `wasm32` は非実行権限のまま | I3 |
| 同一ハンドラ内 2 回 `Resume` を含む `FrontendCoreModule` | [ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) I3 どおり構造化エラーで拒否される | I4 |

## 受けいれ条件

- A1: [src/mcore.rs](../../src/mcore.rs)、[src/main.rs](../../src/main.rs)、および [examples/showcase.emet](../../examples/showcase.emet) を実装・更新する。
- A2: `tests/tail_resumptive_unit_and_exe_adr0017.rs` に `adr0017_i1_...` から `adr0017_i4_...` のテストを実装し、既定と `--no-default-features` の双方で全件成功する。
- A3: `sh scripts/build-compiler.sh`、`sh scripts/test-compiler-build.sh`、および `sh scripts/test-emet-poc.sh` がすべて終了コード `0` で通過する。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、7 ターゲット `cargo check`、全テスト、[仕様書](../specifications.md) の更新、および `adr-guard` 検査が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/tail_resumptive_unit_and_exe_adr0017.rs` へ `adr0017_i1_...` から `adr0017_i4_...` を作成し、`perform State.get ()` と `params = []` の失敗および `--emit exe` 権限不足による失敗を先に確かめる。
- **余剰引数・評価順検証（I1）**: `params = []` かつ `args = [UnitLit]` の同一関数内および越境呼び出しに加え、`params = [x]` に対して 2 引数（第 2 引数に副作用つきまたは計算依存）を渡した場合の実行結果を検証し、引数不足（`params.len() > args.len()`）はエラーとなることを確認する。
- **Emet フルフロー検証（I2, A3）**: `examples/showcase.emet` について `test-compiler-build.sh` と `test-emet-poc.sh` を完走させ、さらに `lower-emet` の `MCOR` バイナリ経由出力が 1 段出力とバイト一致することを確認する。
- **実行権限テスト（I3）**: ホストネイティブターゲットで `--emit exe` と `--emit auto` と `--emit obj` と `wasm32-unknown-unknown` を CLI サブプロセス実行し、`std::os::unix::fs::PermissionsExt` でパーミッションおよびホスト `--emit exe` の直接実行を検証する。

## トレードオフ

- **マルチショットを今回実装せず [examples/showcase.emet](../../examples/showcase.emet) 側を単一ショット `GeneralCont` へ揃える理由**: マルチショット継続は継続クロージャ全体の複製と参照カウントの線形管理を伴い、[ADR 0012](0012-general-handle-branches-and-dynamic-effects.md) が別 ADR 送りとした大きい課題である。まず現行仕様である単一ショット `GeneralCont` と分岐を含む正規ショーケースを通すことで、`emet` 連携の障害を取り除く。
- **`inline_tail_resumptive` でも余剰引数を `Let` 束縛で残す理由**: `bind_handler_params` と同じ契約へ揃えることで、Emet 由来の `()`（`UnitLit`）だけでなく任意の正格言語が渡す複数余剰引数の評価副作用を落とさずに済む。不要な `UnitLit` 等は既存の `TotalPure` 死滅束縛除去が即座に消すため実行時オーバーヘッドはない。

## 参考文献

- [ADR 0012: Handle 内分岐と関数境界を越える一般 Algebraic Effect の静的降下](0012-general-handle-branches-and-dynamic-effects.md)
- [ADR 0016: バイナリ形式 mcore-ir の採用、mcore-ir JSON の破棄、およびクレート直接入力 API の整備](0016-binary-mcore-ir-and-crate-api.md)
