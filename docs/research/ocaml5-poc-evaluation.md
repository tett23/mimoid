# OCaml 5 の PoC 実装による mcore-ir v1 と Algebraic Effects の実測評価

本文書は、[ADR 0011](../adr/0011-frontend-core-ir-boundary.md) で導入した `mcore-ir v1` JSON 境界を用いて OCaml 5 の `Lambda` IR から `mimoid` へ接続する PoC を構築し、実機実行に基づいて Algebraic Effects、ADT、再帰変換の振る舞いと残課題を評価した結果である。

## 評価の対象と接続方式

比較のため、同一の OCaml ソースコードから OCaml 5.5.2 公式コンパイラと `mimoid` バイナリ（`--no-default-features`）の双方へコンパイルできるベンチマーク群（`bench.ml`、`bench_run.ml`、および循環値調査用の `cyclic_probe.ml`）を用意した。
接続方式としては、[ADR 0011](../adr/0011-frontend-core-ir-boundary.md) の `mcore-ir v1` JSON 境界を採用し、OCaml 5.5.2 の `compiler-libs` を用いる変換器 `ocaml5_to_mcore` をリポジトリ外の作業領域に作成した。

変換器 `ocaml5_to_mcore` は、`Translmod.transl_implementation` の出力に `Simplif.simplify_lambda` を適用した後の `Lambda` IR を走査し、`mcore-ir v1` JSON へ写像する。
`Simplif.simplify_lambda` を前段に挟むことで、`match` 式や `Effect.Deep.match_with` のハンドラ分岐から `Lstaticraise` と `Lstaticcatch` が消去され、単純な `Lifthenelse` と `Lswitch` の木を得られる。
型表現については、`Pintval` を `"scalar"`、その他のボックス化値や多相値を `"unknown"` に対応付け、代数的データ型はタグとアリティから `MakeCon` と `Case` へ変換した。
Algebraic Effects は、`Stdlib__Effect` のフィールド参照（`Deep.match_with` と `Deep.continue`）と `Pperform` プリミティブを認識して `Handle`、`Perform`、`Resume` へ写像し、`resume` の出現回数と位置からハンドラ種別（`tail_resumptive`、`abortive`、`general_cont`）を判定した。

ベンチマークには次の 7 関数を含め、Apple Silicon（`aarch64-apple-darwin`）、OCaml 5.5.2（`ocamlopt -O2`）、Node.js（WebAssembly 実行）、および Apple `clang -O2`（`mimoid` が出力した `aarch64-apple-darwin` `.o` のリンク実行）で比較した。

- `tree_bench 10`（`sum_tree (flip_tree (mk_tree 10))`）: `Leaf` と `Node` からなる二分木の構築・反転・総和。期待値は `2048`。
- `sum_acc 100000 0`: 末尾再帰による累積和。期待値は `5000050000`。
- `sum_non_tail 50000`: 非末尾再帰による総和。期待値は `1250025000`。
- `is_even 100000` / `is_odd`: 相互末尾再帰。期待値は `1`。
- `state_effect 5`: `Ask`（`10` を返す）と `Yield`（引数の 2 倍を返す）の 2 つの `TailResumptive` ハンドラを連続で呼ぶ効果処理。期待値は `40`。
- `non_tail_effect ()`: ハンドラ側が `100 + Effect.Deep.continue k 20` を行う非末尾継続（`GeneralCont`）。期待値は `125`。
- `abort_direct ()`: `Effect.perform Ask + 5` を途中で破棄して `999` を返す大域脱出（`Abortive`）。期待値は `999`。

## 実測結果の比較

`bench_run.ml` を `ocaml5_to_mcore` で `mcore-ir v1` JSON に変換し、`mimoid compile bench_run.mcore.json --input-format mcore-ir --stats` を実行した結果を次表に示す。

| 指標 | `ocamlopt -O2` (Native) | `mimoid` Wasm (Node.js) | `mimoid` ARM64 (`--emit obj` + `clang -O2`) | `mimoid` ARM64 (`--emit exe`) |
| --- | --- | --- | --- | --- |
| `tree_bench(10)` | `2048` | `2048` | クラッシュ (`exit 139`, `d=0` でも発生) | 未計測 |
| `sum_acc(100000, 0)` | `5000050000` | `5000050000` | `5000050000` | 未計測 |
| `sum_non_tail(50000)` | `1250025000` | `1250025000` | クラッシュ (`exit 139`, `n=0` でも発生) | `1250025000` (`exit 0`) |
| `is_even(100000)` | `1` | `1` | `1` | 未計測 |
| `state_effect(5)` | `40` | `40` | `40` | 未計測 |
| `non_tail_effect()` | `125` | `125` | `125` | 未計測 |
| `abort_direct()` | `999` | `999` | `999` | 未計測 |
| 効果 10万回ループ合計時間 | `24.855 ms` | `6.127 ms` | `0.253 ms` | 未計測 |
| 木再帰込み 1000回ループ合計時間 | `9.18 ms` | `19866.65 ms` | 未実行（CPS 経路でクラッシュ） | 未実行 |
| 出力サイズ | `1.1M` | `9.7K` (`.wasm`) | `16K` (`.o`) / `53K` (リンク後) | 未記録 |

`mimoid` 側の最適化統計（`--stats`）では、`tail_resumptive_handlers: 1`、`general_cont_handlers: 2`、`reuse_allocs: 3`、`loops_lowered: 5`、`tail_calls_emitted: 10`、`cps_functions_converted: 4`、`trampolines_lowered: 12`、`rc_drops_emitted: 40` が記録された。
また、`--dump-mcore` の出力では、`state_effect` の `Ask` と `Yield` がクロージャやファイバ確保を一切伴わない純粋な `Let` と算術演算へ展開され、`non_tail_effect` は抽出された継続 `_kcont_0` がインライン化されて `100 + (20 + 5)` へ、`abort_direct` は `IntLit(999)` へ畳み込まれていた。

### 静的効果最適化の優位性と CPS トランポリンの代償

`state_effect 5 + non_tail_effect () + abort_direct ()` を 10万回繰り返すマイクロベンチマーク（検証合計値 `116400000`）では、`ocamlopt -O2` の `24.855 ms` に対し、`mimoid` Wasm が `6.127 ms`、`mimoid` ARM64 ネイティブが `0.253 ms` となった。
OCaml 5 の標準ランタイムが `caml_perform` によるファイバスタック切替と再帰呼び出しを伴うのに対し、`mimoid` は [mcore.rs](../../src/mcore.rs) のハンドラ分類によって `TailResumptive`、`GeneralCont`、および `Abortive` を静的インライン化と継続リフティングで消去できるため、本ケースでは ARM64 上でネイティブ OCaml より約 98 倍高速に動作した。

一方で、`mk_tree`、`sum_tree`、`flip_tree`、および `sum_non_tail` は非末尾再帰を含むため、[ADR 0004](../adr/0004-auto-trampoline-fallback.md) の自動 CPS 変換とトランポリン変換が発動し、1000 回の `tree_bench 10` ループは `ocamlopt -O2` の `9.18 ms` に対して Wasm で `19866.65 ms` を要した。
これは、木構造の二分再帰の各ノード呼び出しごとにトランポリン用クロージャと環境ボックスが動的確保および参照カウント操作を受けるためである。

## 実験で露出した課題と原因の切り分け

今回の OCaml 5 PoC により、`mimoid` 本体に 2 つの実装課題と 1 つの表現上の制約が確認された。

### 1. `Handle` 内の分岐および関数境界を越えた `Perform` が未処理エラーになる

`bench.ml` に含めた `abort_effect flag`（`Effect.Deep.match_with` の本体が `if flag > 0 then Effect.perform Ask else 7`）をコンパイルすると、`mimoid: compile error: unhandled algebraic effect operation 'Ask'` で失敗した。
これは [mcore.rs](../../src/mcore.rs) の `lower_general_handle` が呼び出す `split_first_perform` が `Perform`、`If.cond`、`Prim.args`、および `Let.value` のみを探索し、`If.then_br`、`If.else_br`、`Case` の各分岐、`Let.body`、ならびに `Handle` 内から呼ばれた別関数内部の `Perform` を展開できないためである。
分岐内の `TailResumptive` はボトムアップ置換 `inline_tail_resumptive` で処理できる一方、`GeneralCont` や `Abortive` を含む分岐および動的呼び出しには汎用化が必要になる。

### 2. ARM64 の `--emit obj` 出力で CPS トランポリン経路が SIGSEGV する

`bench_run.wasm` では全 7 関数が正答を返した一方、同一の `bench_run.mcore.json` から `--target aarch64-apple-darwin --emit obj` で生成したオブジェクトファイルを `clang -O2` でリンク実行すると、`sum_non_tail(0)` と `tree_bench(0)` が即座に `exit 139`（SIGSEGV）で終了した。
切り分けのため、単一のコンストラクタ確保と解放のみを行う関数 `mk_box` を `--emit obj` でコンパイルして実行したところ `42`（`exit 0`）を返し、通常のヒープ確保と `__mimoid_drop` 単体は正常に動作した。
さらに、同じ `bench_run.mcore.json` に `main` を足して `--emit exe`（アリーナ確保のみで `__mimoid_drop` の `_free` が有効にならないモード）でビルドして実行したところ、`sum_non_tail(50000)` は `1250025000`（`exit 0`）を返した。
したがって、原因は `--emit obj` 時に有効化される Perceus の `__mimoid_drop` と自動 CPS トランポリン（[mssa.rs](../../src/mssa.rs) の `__tramp_apply_step_1` や [aarch64.rs](../../src/native/aarch64.rs) の `__mimoid_apply1_step` 周辺）の間のライフタイムまたはコード生成不整合にあると特定できた。詳細な不具合箇所の特定は次段の調査対象とする。

### 3. 正格言語における循環値（`caml_alloc_dummy` / `caml_update_dummy`）の表現

`cyclic_probe.ml` で `let rec ones = Cons (1, ones)` を `ocamlc -dlambda` で確認したところ、OCaml 5 は `(let (ones = (caml_alloc_dummy 2)) (seq (caml_update_dummy ones (makeblock 0 (int,*) 1 ones)) ...))` というミュータブルなバックパッチ命令列を生成した。
`mcore-ir v1` には [ADR 0009](../adr/0009-cyclic-letthunk-and-perceus-drop.md) の `LetThunk` しかなく、正格言語由来のインプレース書き換えによる循環値構築を直接表すプリミティブは現時点では存在しない。

## 次のステップ

以上の結果から、他言語フロントエンド（F# や Koka 等）の追加 PoC へ進む前に、露出したいずれの課題もフロントエンド共通の障害になるため、次の順で対処するのが妥当である。

1. `Handle` 内の `If` / `Case` 分岐および関数越しの一般継続 `Perform` を扱えるようにする ADR を起票し、設計・実装する。
2. `--emit obj` 有効時の ARM64 CPS トランポリン経路における SIGSEGV（`__mimoid_drop` とトランポリンの整合性）を修正する ADR を起票し、設計・実装する。
3. 上記 2 件の実装と回帰テストの完了後、Koka および F# の `mcore-ir v1` PoC 実験を実施する。

なお、項目 1 と 2 は [ADR 0012](../adr/0012-general-handle-branches-and-dynamic-effects.md) と [ADR 0013](../adr/0013-aarch64-obj-trampoline-perceus-crash-fix.md) で解消し、項目 3 の結果は [F# 8 と Koka 3.2.9 の PoC 評価](fsharp-and-koka-poc-evaluation.md) に記録した。
さらに [ADR 0014](../adr/0014-bounded-direct-recursion-with-trampoline-fallback.md) と [ADR 0015](../adr/0015-known-closure-and-constructor-unboxing.md) を統合した後の再計測結果は [ADR 0014 と ADR 0015 統合後の 3 言語 PoC 再計測結果](adr0014-0015-poc-benchmark-comparison.md) に記録した。
