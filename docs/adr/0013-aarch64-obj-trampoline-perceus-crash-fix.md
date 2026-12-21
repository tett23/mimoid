# ADR 0013: ネイティブ `--emit obj` 出力における CPS トランポリンと Perceus の実行時整合性修正

Status: accepted

## 文脈

[OCaml 5 の PoC 実装による実測評価](../research/ocaml5-poc-evaluation.md) において、WebAssembly（Node.js）では正常終了した自動 CPS トランポリン経由の関数（`sum_non_tail` および `tree_bench`）を `--target aarch64-apple-darwin --emit obj` で出力し、システム `clang` でドライバとリンクして実行するとクラッシュする現象が確認された。

これまで [ADR 0004](0004-auto-trampoline-fallback.md) のネイティブ実行テストは主に `--emit exe`（スタンドアロン実行バイナリ出力）で検証されており、`--emit obj`（[ADR 0010](0010-mold-native-link-boundary.md) でも利用される外部リンカ向けのオブジェクト出力）での CPS トランポリン実行は十分検証されていなかった。
他言語フロントエンドの PoC や外部 C/システムランタイムとのリンク実行を安定させるため、`--emit obj` 出力時にも自動 CPS トランポリンと Perceus 参照カウントが安全に動作するよう原因を特定し修正する必要がある。

## 調査した事項

現行 `main`（`50785dfd89e1ba0c0ddbfc4730299883bd769702`）上で、OCaml 5 PoC 由来の `bench_run.mcore.json` と切り分けテストを用いて次の事実を確認した。

- [tests/trampoline_adr0004.rs](../../tests/trampoline_adr0004.rs)（492–535 行）の `aarch64-apple-darwin` 実行テストはすべて `NativeEmitMode::Exe`（`as_exe = true`）を使用している。
  [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（509–518 行および 700–745 行）では、`as_exe = true` のときは静的アリーナからの確保のみを行い `__mimoid_drop` による `_free` 解放を行わないのに対し、`as_exe = false`（`--emit obj`）のときは `_calloc` と再帰的 `__mimoid_drop` + `_free` を生成する。
- `bench_run.mcore.json` から `--target aarch64-apple-darwin --emit obj` で生成したオブジェクトを `clang` でリンクして実行したところ、非 CPS 関数（`sum_acc`、`is_even`、`state_effect`、`non_tail_effect`、`abort_direct`）はすべて正答を返し、`exit 0` で終了した。
- 一方、自動 CPS トランポリンが適用された `sum_non_tail` と `tree_bench` は、`--emit obj` 経路でのみリンク・最適化条件に応じた異常（`clang -O2` では `sum_non_tail(0)` が `exit 139` SIGSEGV、`clang -fsanitize=address -O2` では `sum_non_tail(10)` が `sum_non_tail__cps+0x28` 配下で `SEGV on unknown address 0x000000000020`、`clang -O0` では `0..3` のみ通過）を示した。
- 単一のヒープ割り当てと解放のみを行う最小プログラム（`mk_box`：`MakeCon` と `Case` を 1 回ずつ実行）は、`--target aarch64-apple-darwin --emit obj` + `clang -O2` で `42`（`exit 0`）を返した。
- 同じ `bench_run.mcore.json` に `main` を追加して `--target aarch64-apple-darwin`（`--emit exe`）でコンパイル・実行すると、`sum_non_tail(50000)` は `1250025000`（`exit 0`）を返した。

上記より、不具合は通常のヒープ確保・解放一般ではなく、`--emit obj`（`as_exe = false`）の生成経路と自動 CPS トランポリン（[src/mssa.rs](../../src/mssa.rs) の `lower_trampolines`・`__tramp_apply_step_*`、Perceus 参照カウント挿入、および [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs) あるいは [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) のトランポリン／クロージャ／ABI 生成）の相互作用にあると特定できる。詳細な命令レベルの根本原因（Perceus 所有権・`Drop` タイミング・`Closure` 解放・またはレジスタ退避や呼び出し規約の不整合）は本 ADR の実装時にデバッグテストにより確定する。

## 実装すること

1. **根本原因の特定と再現最小テストの確立**: `--emit obj` で `sum_non_tail(0)`、`sum_non_tail(50000)`、および二分木再帰の CPS トランポリン（`tree_bench(10)` 相当）が `clang -O2` と AddressSanitizer（`-fsanitize=address`）の双方で失敗する最小再現ケースを確定し、原因となる Perceus `Dup`/`Drop` 規則（`TAG_TRAMP_PACK`、`TAG_TRAMP_MORE`、`TAG_TRAMP_DONE`、`TAG_CLOSURE`）またはネイティブコード生成（`aarch64.rs` / `x86_64.rs`）の不整合を特定する。
2. **修正の適用**:
   - トランポリンステップ関数（`__tramp_thunk`、`__tramp_apply_step_*`）およびトランポリンループにおける Perceus 所有権・参照カウント（キャプチャ配列や `TRAMP_PACK` 内のクロージャ・環境ボックスの解放順、借用注釈との整合）に不備がある場合は [src/mssa.rs](../../src/mssa.rs) を修正する。
   - ネイティブコード生成の呼出し規約・スタックアラインメント・レジスタ退避（`__mimoid_alloc`、`__mimoid_drop`、`__mimoid_apply1`、`__mimoid_apply1_step`、`__mimoid_dispatch`、あるいはレジスタ割当）に不備がある場合は [src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（同型箇所が [src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs) にもあれば双方）を修正する。
3. **回帰テストの追加**: `--target aarch64-apple-darwin --emit obj`（およびホストが Linux x86_64/ARM64 の場合は対応ターゲットの `--emit obj`）を `cc` でリンク実行し、CPS トランポリンを伴う線形再帰と二分木再帰が正常値・メモリリーク/UAF なしで完走することをテストスイートに追加する。

## 実装しないこと

- `--emit exe` の静的アリーナ方式の廃止。
- 全ランタイムヘルパーの C ライブラリ置き換え。

## 不変条件

- I1: `--emit obj` で生成したオブジェクトをシステムの C コンパイラ（`clang -O0`、`clang -O2`、および利用可能な場合は `-fsanitize=address`）でリンク実行しても、線形非末尾再帰（`sum_non_tail(50000)`）と二分木再帰（`tree_bench(10)` 相当）が SIGSEGV や ASan エラーを起こさず Wasm / `--emit exe` と同一の値を返す。
- I2: トランポリン生成物（`TAG_TRAMP_PACK`、`TAG_TRAMP_MORE`、`TAG_TRAMP_DONE`、`TAG_CLOSURE`）に対する Perceus `__mimoid_drop` で Use-After-Free および二重解放が発生しない。
- I3: 既存の [ADR 0004](0004-auto-trampoline-fallback.md)、[ADR 0007](0007-native-linear-scan-regalloc.md)、[ADR 0009](0009-cyclic-letthunk-and-perceus-drop.md)、および [ADR 0010](0010-mold-native-link-boundary.md) の全テストが回帰しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `--emit obj` の `sum_non_tail(0)` および `sum_non_tail(50000)`（`-O0` / `-O2`） | `0` と `1250025000` を返し `exit 0` で終了する | I1, I2 |
| `--emit obj` の二分木再帰 `tree_bench(10)`（`-O2` / ASan） | `2048` を返し UAF や二重解放を起こさない | I1, I2 |
| `--emit obj` の非 CPS 関数・効果ハンドラ関数群 | 従来どおり正答を返す | I3 |
| `--emit exe` の既存全トランポリンテスト | 変更前と変わらずすべて通過する | I3 |

## 受けいれ条件

- A1: 根本原因を特定・修正したうえで、`tests/trampoline_obj_adr0013.rs`（または `tests/trampoline_adr0004.rs` への追記ではない新規テストファイル）に `adr0013_i1_...` から `adr0013_i3_...` を実装する。
- A2: `aarch64-apple-darwin` 環境において、`--emit obj` + `cc -O2`（および `-fsanitize=address`）で `sum_non_tail(50000)` と `tree_bench(10)` 相当のテストが通過することを確認する。
- A3: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、`cargo test --locked --no-default-features --lib --bins --tests`、および `adr-guard` が通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/trampoline_obj_adr0013.rs` へ `mimoid::compile_mcore_json`（`NativeEmitMode::Obj`）+ `cc -O2` リンク実行で `sum_non_tail(50000)` と `tree_bench(10)` を検証するテストを書き、現状で失敗することを先に確かめる。
- **検証マトリクス**: C ドライバを `-O0`、`-O2`、およびホストで ASan が使える場合は `-fsanitize=address` でリンクして実行し、呼び出し元最適化水準やアロケータの違いによるレジスタ・スタック・ライフタイム依存の再発を防ぐ。

## トレードオフ

- **Perceus 解放とバウンスの単純化 vs 複雑化**: トランポリン境界でのクロージャ所有権と `__mimoid_drop` の関係を明確化することで、実行オブジェクト（`--emit obj`）のメモリ安全性を保証できる。追加の参照カウント操作が入る場合でも、対象はすでに動的確保を行う非末尾 CPS 経路に限られるため、`TailResumptive` や末尾再帰ループの性能には影響しない。

## 参考文献

- [OCaml 5 の PoC 実装による mcore-ir v1 と Algebraic Effects の実測評価](../research/ocaml5-poc-evaluation.md)
- [ADR 0004: 自動トランポリンフォールバック](0004-auto-trampoline-fallback.md)
- [ADR 0009: 循環 LetThunk 評価と Perceus 所有権・再利用・Drop 最適化](0009-cyclic-letthunk-and-perceus-drop.md)
- [ADR 0010: mold 連携の設計方針とネイティブリンク境界の整理](0010-mold-native-link-boundary.md)
