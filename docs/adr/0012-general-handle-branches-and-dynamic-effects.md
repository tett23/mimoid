# ADR 0012: Algebraic Effects 一般継続ハンドラの分岐・複数 Perform・動的呼出対応

Status: accepted-pending

## 文脈

[ADR 0011](0011-frontend-core-ir-boundary.md) で言語非依存の入力契約 `mcore-ir v1` を導入し、[OCaml 5 の PoC 実装による実測評価](../research/ocaml5-poc-evaluation.md) を行った結果、既存の最適化器は `TailResumptive`、`GeneralCont`、および `Abortive` をランタイムファイバなしで静的に高速化できることが確認された。
しかし、同じ実験の中で、`Handle` の本体に `if ... then perform ... else ...` のような条件分岐が含まれるだけで `mimoid: compile error: unhandled algebraic effect operation 'Ask'` が発生し、コンパイルに失敗することも判明した。

これは、次に検証を予定している Koka や OCaml 5 の実用プログラムにおいて致命的な制約となる。
言語仕様としてパターンマッチの枝やヘルパー関数の内側で `Perform` を呼ぶ記述は一般的であり、静的効果最適化の枠組みを保ったまま、分岐・連続 `Perform`・関数越しの動的効果処理へ対応する必要がある。

## 調査した事項

現行 `main`（`50785dfd89e1ba0c0ddbfc4730299883bd769702`）の [src/mcore.rs](../../src/mcore.rs) と [src/mssa.rs](../../src/mssa.rs)、および OCaml 5 PoC の実験結果から次の事実を確かめた。

- [src/mcore.rs](../../src/mcore.rs)（703–764 行）の `lower_handles_in_expr` は、全ハンドラが `HandlerKind::TailResumptive` の場合に限り `inline_tail_resumptive`（`rewrite_bottom_up` による全式走査）を適用する。
  そのため、`TailResumptive` のみの場合は `If` や `Case` の枝の中にある複数の `Perform` も問題なく置換される。
- 一方、ハンドラ群に 1 つでも `GeneralCont` または `Abortive` が含まれる場合、732 行目は `lower_general_handle`（766–839 行）を呼ぶ。
- `lower_general_handle` は `split_first_perform(&body, &k_param)`（841–906 行）を 1 回だけ呼んで最初の `Perform` とその限定継続 `_kcont` を切り出す。
  `split_first_perform` が再帰するのは `Perform`、`If.cond`、`Prim.args`、および `Let.value` の 4 変種のみであり、`If.then_br`、`If.else_br`、`Case` の各分岐、`Let.body`、`App.args`、`CallClosure`、`MakeCon.fields` 内の `Perform` を検出できない。
- また、`lower_general_handle` は 1 回の `split_first_perform` で切り出した `cont_final` の中に別の `Perform` が残っていても再帰的に同じハンドラを被せないため、同一 `Handle` ブロック内の 2 回目以降の `Perform`（非 `TailResumptive` 混在時）は未処理のまま残る。
- さらに、`Handle` 本体から呼ばれる別のトップレベル関数やクロージャ内部に `Perform` がある場合、`lower_algebraic_effects` が `Handle` 本体の構文木のみを見るため展開されない。
- 未展開の `CoreExpr::Perform` が `mCore` に残ったまま [src/mssa.rs](../../src/mssa.rs)（1174 行）の SSA 降下に渡ると、`LowerError`（`"unhandled algebraic effect operation '{op}'"`）でコンパイルが失敗する。

## 実装すること

既存の `TailResumptive` のゼロアロケーション最適化を一切後退させず、汎用 Algebraic Effects を以下の 2 段階で拡張する。

### 1. 同一関数内の構造拡張（分岐分配・全式走査・反復ハンドル）

- **制御フローへのハンドラ分配**: `lower_general_handle` において、`Handle { body, handlers, ret }` の `body` 先頭（または `split_first_perform` で純粋な束縛や条件部をくくり出した後）が `If` または `Case` である場合、`ret` 節の重複を避けるため継続 `_kret` を必要に応じて関数へリフティングしたうえで、各分岐の枝へ `Handle` を押し下げる。
  これにより、片側の枝だけに `Perform` がある `if flag > 0 then perform Ask else 7` や、双方の枝で異なる `Perform` を呼ぶ分岐が正しく処理される。
- **`split_first_perform` の評価順走査拡張**: `Let.body`、`MakeCon.fields`、`App.args`、`CallClosure.closure`・`CallClosure.args`、および `Force` を左から右の評価順で走査対象に加え、任意の式の位置にある `Perform` から限定継続を切り出せるようにする。
- **残余 `Perform` への反復ハンドル**: `lower_general_handle` が切り出した限定継続本体（`cont_final`）に同一 `handlers` が扱うべき `Perform` が残っている場合、その継続本体を同じ `handlers`（`ret: None`、`ret` はハンドル境界に 1 回だけ残す）で再度 `Handle` として包み、1 つの `Handle` ブロック内で連続して起きる複数回の一般継続・混合 `Perform` をすべて展開する。

### 2. 関数境界を越える動的 `Perform` の静的降下（コールグラフ解析＋証拠渡し・バウンス降下）

- **到達可能性解析（`can_perform`）**: `CoreProgram` の静的コールグラフ（直接呼び出し `App` およびハンドラ捕捉されない `Perform` を含むクロージャ生成を含む）から、未処理の `Perform` 操作名集合を起こしうる関数をボトムアップで特定する。
  `Perform` を含まない純粋関数には追加引数もラッパーも一切生成しない。
- **純粋 `TailResumptive` 越境の軽量証拠渡し**: 関数越しの効果操作がすべて `TailResumptive` ハンドラで捕捉される場合、ハンドラの操作本体をクロージャ化して暗黙の証拠パラメータとして渡し、呼び出し先では `Perform` を証拠クロージャの直接呼び出しへ降下する。
- **`GeneralCont` / `Abortive` 越境のバウンス降下（単一ショット限定継続）**: 関数境界を越えて `GeneralCont` または `Abortive` が発火しうる経路に対しては、既存のトランポリンと同様の明示的継続キャプチャ（または `Perform` された操作名・引数・残余継続のバウンス表現）を用いて呼び出し元 `Handle` まで制御を巻き戻し、ハンドラ本体（および `Resume` での限定継続再開）を実行する。
  これにより、外部ランタイムファイバや C スタック切替なしに Wasm およびネイティブ双方で越境効果を実行する。

## 実装しないこと

- 同一の限定継続 `k` を 2 回以上 `Resume` するマルチショット継続（再現的継続コピーや線形型検査の拡張は別 ADR で扱う。ハンドラ内で `Resume` が 2 回以上出現する既存の多相/複数再開ケースや、捕捉されないトップレベル `Perform` は明示的エラーとする）。
- `CoreExpr::Perform` 用の OS スレッドやファイバ切替ランタイムの新設。
- 本 ADR での OCaml / F# / Koka フロントエンドツールの `mimoid` 本体への取り込み。

## 不変条件

- I1: ハンドラがすべて `TailResumptive` であり同一関数内で完結する既存の境界では、最適化後の `mCore` に追加のクロージャ確保やバウンス生成が入らない。
- I2: `Handle` 本体の `If` 分岐・`Case` 分岐・`Let.body`・`Prim`/`App`/`MakeCon` 引数・および複数連続 `Perform` に含まれる `Abortive` と `GeneralCont` の `Perform` は、コンパイルエラーにならず全ターゲットで期待値を返す。
- I3: `Handle` 内から呼ばれた別関数（直接呼出および再帰呼出を含む）の内部で発生した `Perform`（`TailResumptive`、`GeneralCont`、`Abortive`）は、該当ハンドラにより捕捉され、未捕捉の場合のみ構造化エラーとなる。
- I4: `can_perform` に該当しない純粋関数群では、生成コードおよび既存の全ベンチマーク経路に関数シグネチャ変更やオーバーヘッドが波及しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Handle` 内 `if flag > 0 then perform Ask else 7`（`Abortive` / `GeneralCont`） | `flag=1` と `flag=0` の双方でコンパイル成功し、正答を返す | I2 |
| `Handle` 内 `Case` 式の 2 以上の枝で別々の `Perform` を実行 | 選んだ枝のハンドラのみが実行され、`ret` 節は 1 回だけ評価される | I2 |
| 1 つの `Handle` 内で `TailResumptive` と `GeneralCont` を連続実行 | 両方の `Perform` が展開され、未処理 `Perform` エラーにならない | I1, I2 |
| `Handle` 外に定義した再帰関数 `f(n)` の内部から `perform Ask` を呼ぶ | `Handle` のハンドラ（`Abortive` / `GeneralCont` / `TailResumptive`）が正しく捕捉・再開する | I3 |
| 捕捉する `Handle` が存在しないトップレベル `Perform` | パニックせず構造化エラー（`unhandled algebraic effect operation`）を返す | I3 |
| `Perform` を一切含まない純粋モジュール（既存ベンチマーク等） | 既存の `TailResumptive` インライン化および純粋関数のコード生成が回帰しない | I1, I4 |

## 受けいれ条件

- A1: [src/mcore.rs](../../src/mcore.rs) に分岐分配・`split_first_perform` 拡張・反復ハンドル・越境 `Perform` 静的降下を実装し、`--no-default-features` と既定ビルドの双方で全ターゲット（Wasm・Darwin ARM64・Linux x86_64/ARM64）がコンパイルできる。
- A2: 新規テストファイル（`tests/general_effects_adr0012.rs` 予定）に `adr0012_i1_...` から `adr0012_i4_...` の自動テストを実装し、Wasm（Node.js）および利用可能なネイティブターゲットで実機実行結果が一致する。
- A3: [OCaml 5 PoC 評価文書](../research/ocaml5-poc-evaluation.md) で失敗した `abort_effect flag`（`If` 分岐の一方に `Abortive` な `Perform` を含む式）相当の `mcore-ir v1` JSON がエラーなくコンパイルおよび実行できる。
- A4: `cargo fmt --all -- --check`、`cargo clippy --workspace --all-targets -- -D warnings`、`cargo test --workspace --locked --all-targets`、`cargo test --locked --no-default-features --lib --bins --tests`、および文書更新（[仕様書](../specifications.md)）と `adr-guard` がすべて通過する。

## テスト設計

- **TDD 手順**: 実装前に `tests/general_effects_adr0012.rs` へ `adr0012_i1_...` から `adr0012_i4_...` を作成し、`If` 枝内 `Perform` および越境関数内 `Perform` が `unhandled algebraic effect operation` で失敗することを先に確かめる。
- **単体・結合テスト**: `mcore-ir v1` JSON（`compile_mcore_json`）および `CoreProgram` を用いて、`If` 枝・`Case` 枝・同一 `Handle` 内複数 `Perform`（`TailResumptive` + `GeneralCont` 混在）・ヘルパー関数越しの `Perform`・再帰中 `Perform`・未捕捉 `Perform` エラーをすべて網羅する。
- **生成実行検証**: Node.js による Wasm 実行と `aarch64-apple-darwin` 実行で、`ret` 節が分岐後・継続再開後の各経路でちょうど 1 回だけ評価されることを確認する。

## トレードオフ

- **証拠渡し + バウンス表現 vs ランタイムファイバ**: ランタイムファイバ（C スタック切替）を導入すると、O(1) のレジスタやスタック操作で一般効果を書ける反面、Wasm の標準 MVP との非互換やネイティブ ABI 依存が増大する。
  本 ADR では既存のクロージャとバウンス（トランポリン）表現の延長として静的降下を行うため、Wasm を含む全 7 ターゲットへの移植性を保ち、`TailResumptive` のゼロコスト性も維持できる。
- **分岐複製による `Handle` 押し下げのコードサイズ**: `If` / `Case` の各枝へ `Handle` を分配するとハンドラ側のコードが枝数に応じて複製され得るが、`ret` 節を事前に関数へリフティングし、`handlers` 内の大きな本体も関数化して呼ぶことでコード膨張を抑える。

## 参考文献

- [OCaml 5 の PoC 実装による mcore-ir v1 と Algebraic Effects の実測評価](../research/ocaml5-poc-evaluation.md)
- [ADR 0004: 自動トランポリンフォールバック](0004-auto-trampoline-fallback.md)
- [ADR 0011: フロントエンド非依存 mCore 入力契約（mcore-ir v1）と Emet 降下境界の分離](0011-frontend-core-ir-boundary.md)
- Xie, N., & Leijen, D. (2021). Generalized Evidence Passing for Effect Handlers. *Proceedings of the ACM on Programming Languages (ICFP)*.
