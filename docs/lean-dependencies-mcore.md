# Lean の公理と定理の依存関係 (mCore の意味の定義)

- 調べたコミット: `4bc3120097219c5bbbac078fdb52a18e18cba26d`
- Lean のバージョン: `Lean (version 4.36.0, arm64-apple-darwin24.6.0, commit 611c117bfaf7b7ae1cfcf246ce6fba31e8f509e9, Release)`
- 範囲: `formal/mcore/` ([ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の段階 1)
- 更新した日付: 2027-01-01

`scripts/ci/check-mcore-proofs.sh` が、この文書の範囲の全てのファイルを検査する。
`sorry` と独自の公理は無い。
定理と、依存の情報を持つ型クラスのインスタンスは、合わせて 183 個ある。

## 公理の一覧

使う公理は、Lean の標準の公理だけである。

| 公理 | 概要 | なぜ必要か | 由来 | 依存する定理の数 |
| --- | --- | --- | --- | --- |
| `propext` | 同値な命題は等しい | `simp` と、`match` の式についての補題から入る | Lean の標準 | 180 |
| `Quot.sound` | 関係のある値は、商で等しい | 関数の外延性 (`funext`) と、標準ライブラリの `BitVec` の補題から入る | Lean の標準 | 8 |
| `Classical.choice` | 空でない型から値を選べる | 標準ライブラリの `BitVec` と `Int` の補題から入る | Lean の標準 | 4 |

## モジュールの依存図

実線は、上のモジュールの定理を、下のモジュールの定理が使うことを表す。

```mermaid
flowchart TB
  Syntax["Mimoid.Syntax"]
  Eval["Mimoid.Eval"]
  Run["Mimoid.Run"]
  Spec["Mimoid.Spec"]
  Lib["Mimoid.Lib"]
  TotalsProof["examples/TotalsProof"]
  NestedKagiProof["examples/golem/NestedKagiProof"]
  Folds["tests/Folds"]
  Library["tests/Library"]
  Ops["tests/Ops"]
  Eval --> Run
  Eval --> Spec
  Eval --> Lib
  Eval --> Ops
  Run --> Ops
  Spec --> Library
  Lib --> TotalsProof
  Lib --> NestedKagiProof
  Lib --> Folds
  Lib --> Library
```

`Mimoid.Syntax` の定理は、実行用の関数の置き換えだけに使う。
そのため、ほかのモジュールの定理からは使われない。

以下の図では、点線が公理への依存を、実線が定理の間の参照を表す。

## Mimoid.Syntax

目的は、mCore の式と値を Lean の型で表すことである。

`nthFn_eq_nthFnRun` は、関数の番号を引く `nthFn` と、実行用の `nthFnRun` が等しいことを示す。
`nthFn` は、カーネルが速く引けるように `List.rec` で書いてある。
Lean は `List.rec` を実行コードにできないので、`@[csimp]` でこの等式を登録し、実行のときだけ置き換える。
置き換えは証明した等式なので、`implemented_by` と違って、解釈器の結果は定義と食い違わない。

```mermaid
flowchart TB
  subgraph axioms["公理"]
    Quot_sound["Quot.sound"]
    propext["propext"]
  end
  Mimoid_nthFn_eq_nthFnRun["nthFn_eq_nthFnRun"]
  Quot_sound -.-> Mimoid_nthFn_eq_nthFnRun
  propext -.-> Mimoid_nthFn_eq_nthFnRun
```

## Mimoid.Eval

目的は、mCore の式の意味を、値を導く関係 `Eval` で定めることである。

### 命題を読むための定義

| 定義 | 意味 |
| --- | --- |
| `Eval P ρ J e v` | プログラム `P`、変数の値 `ρ`、join の一覧 `J` のもとで、`e` は停止して `v` になる |
| `Evals P ρ es vs` | 式の列 `es` は、左から順に停止して `vs` になる |
| `Calls P f vs w` | 関数 `f` を `vs` で呼ぶと、停止して `w` になる |
| `Forces P v w` | `v` の評価を求めると、停止して、遅延していない `w` になる |
| `Op.eval op kind vs` | 演算の結果。意味を与えないときは `none` |

### 意味を与えた演算

意味は、次の実装を読んで合わせた。
「定数の計算」は、`crates/mimoid-ir/src/mcore/simplify.rs:1554-1574` と `crates/mimoid-ir/src/mssa/cfg.rs:1507-1543` にある。
Wasm は `crates/mimoid-wasm/src/wasm/codegen.rs`、aarch64 と x86-64 は `crates/mimoid-native/src/` の `aarch64.rs` と `x86_64.rs` の行である。

| 演算 | 印 | 意味 | Wasm | aarch64 | x86-64 |
| --- | --- | --- | --- | --- | --- |
| `add` `sub` `mul` | `wrap64` | `2^64` で折り返す | 1171-1173 | 7021-7023 | 7591 |
| `neg` | `wrap64` | `0 - a` を折り返す | 645 | 6686 | 7149 |
| `eq` `ne` `lt` `le` `gt` `ge` | `wrap64` | 符号つきで比べる | 1188-1211 | 7034-7057 | 7552 |
| `div` | なし | 0 の側へ切り捨てる。0 で割ると 0、最小値を -1 で割ると最小値 | 974-1018 | 7029 | 7513 |
| `mod` | なし | 符号は被除数と同じ。0 で割ると被除数 | 974-1018 | 7030 | 7513 |
| `uDiv` `uMod` | なし | 符号なし。0 で割ると、どちらも 0 | 953-973 | 7064 | 7619 |
| `uLt` `uLe` `uGt` `uGe` | なし | 符号なしで比べる | 1226-1241 | 7079-7094 | 7641 |
| `bitAnd` `bitOr` `bitXor` | なし | ビットごと。真偽値は 0 と 1 なので、二つの真偽値にも働く | 1220-1222 | 7058-7060 | 7572-7596 |
| `bitNot` | なし | 全てのビットを反転する | 652 | 6690 | 7155 |
| `shl` `ashr` `lshr` | なし | 量の下の 6 ビットだけを使う | 1223-1225 | 7061-7063 | 7601 |
| `strLen` | なし | UTF-8 のバイト数。`2^32` 以上なら意味なし | 692 | 6726 | 7217 |
| `strByteAt` | なし | バイトの値。範囲の外は -1 | 1082 | 7127 | 7716 |
| `exactIsSmall` | なし | 63 ビットに収まるか | 772 | 6764 | 7265 |
| `exactSmallVal` | なし | 63 ビットに収まる整数だけを、64 ビットの整数にする | 779 | 6768 | 7272 |
| `exactFromSmall` | なし | 63 ビットに収まる整数だけを、正確な整数にする | 786 | 6771 | 7278 |
| `add` `sub` `mul` `neg` と比較 | `exact` | 上限の無い整数で計算する | `crates/mimoid-ir/src/mssa/exact.rs` | 同じ | 同じ |

`exact` の印は、二つの正確な整数だけを受け取る。
フロントエンドが `x + 0` と書くときの `0` は `BigIntLit` なので、この規則に当てはまる (`languages/common/src/exact.rs:42-54`)。
正確な整数と 64 ビットの整数を混ぜた演算は、意味なしとする。

`exact` の遅い経路は、ライブラリの関数を呼ぶ。
その関数が正しい値を返すことは、コードを読んで確かめていない。
[ADR 0185](adr/0185-remove-the-4096-bit-limit-of-exact-integers.md) の決定に従った。

`div`、`mod`、`uMod`、ビットごとの演算は、`BitVec` の定義ではなく、`Int` か `Nat` の計算で定めた。
`BitVec` の定義は長い証明を含み、証明を検査するたびに読まれるからである。
`BitVec` の演算と等しいことは、`Mimoid.Lib` の `ofInt_tdiv` などで示した。

### 意味を与えなかったもの

| もの | 理由 |
| --- | --- |
| `append` `strEq` `strSlice` | 空の文字列が null の場合と、そうでない場合がある。`__mimoid_str_eq` は両者を違う文字列とする (`crates/mimoid-wasm/src/wasm/runtime_emit.rs:4266-4315`)。null の文字列がどこから来るかは未確認 |
| `charToStr` `intToStr` | 実行時の関数を読んでいない |
| 浮動小数点の演算と変換 | 段階 1 の値に浮動小数点数が無い |
| `ref*` `array*` `bytes*` | 可変の値は、[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) が段階 1 で意味なしと決めた |
| `uMulHi`、正確な整数の語の操作、`closureArity` | フロントエンドが使えない操作である (`crates/mimoid-ir/src/mcore/ir.rs:143-166`) |
| 真偽値どうしの `eq` などの比較 | 取り決めで、印のある演算は整数だけを受け取る |
| 引数の無い `call` | 生成物は、関数を呼ばずにクロージャを返す (`codegen.rs:511`) |
| 引数の多すぎる `call` | 生成物は一つずつ渡す。結果がクロージャになる場合の規則を、まだ書いていない |
| `assume` の条件が、64 ビットの整数でない変数についてのもの | 条件を使う側 (`simplify.rs:1524-1543`) が、0 との比較だけに使う |

`call` の引数が足りない場合は、残りを待つクロージャになる (Wasm は `runtime_emit.rs:4670`、aarch64 は `aarch64.rs:2105`、x86-64 は `x86_64.rs:2430`)。

`join` の番号は、関数の中で重ならないことを前提とする。
生成物は join の名前を入れ子ごとに戻さない (`crates/mimoid-ir/src/mssa/lower.rs` の `CoreExpr::Join`) ので、重なる番号では意味の定義と食い違う。

### 定理

結論の定理は、I6 と I13 を示す `Eval.det`、`Eval.not_unsupported`、`Eval.not_unresolved`、`Eval.not_meaningless` である。
二つの値を導ける規則があると、実際の動作とは違う値で `Computes` を証明できるので、I13 が要る。

| 名前 | 内容 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `bindAll_length` | 引数を束ねられたなら、変数と値の数は同じである | `Calls.length` | 248 |
| `Calls.length` | 呼び出しが値を返すなら、引数の数は関数の変数の数と同じである | `Eval.det` | 259 |
| `Eval.inv` | 式が値になったなら、その式の規則の前提が成り立つ | `Eval.det`, `Eval.not_meaningless`, `Eval.stuck_force`, `Eval.stuck_ite` ほか 4 個 | 294 |
| `Evals.inv` | 式の列についての同じ性質 | `Eval.det`, `Evals.stuck` | 311 |
| `Calls.inv` | 呼び出しについての同じ性質 | `Eval.det`, `Calls.det` | 320 |
| `Forces.inv` | 評価を求めた値についての同じ性質 | `Eval.det` | 325 |
| `Eval.det` | I13。式の値は高々一つである | `Calls.det`, `Forces.det`, `Evals.det`, `Lazy.delayRec` ほか 3 個 | 338 |
| `Evals.det` | 式の列の値は高々一つである | (結論) | 394 |
| `Calls.det` | 呼び出しの値は高々一つである | `Computes.partially` | 398 |
| `Forces.det` | 評価を求めた値は高々一つである | `Forces.iff` | 403 |
| `Eval.not_unsupported` | I6。`unsupported` はどの値も導かない | `adr0471_i6_used_unsupported_has_no_value`, `adr0471_i6_unsupported_has_no_value` | 408 |
| `Op.eval_unresolved` | 印の要る演算は、`unresolved` では結果を持たない | `Eval.not_unresolved` | 412 |
| `Eval.not_unresolved` | I6。印の要る演算は、`unresolved` ではどの値も導かない | `adr0471_i6_unresolved_has_no_value` | 416 |
| `Op.eval_meaningless` | 意味を与えない演算は、どの印でも結果を持たない | `Eval.not_meaningless` | 436 |
| `Eval.not_meaningless` | I6。意味を与えない演算は、どの値も導かない | `adr0471_i6_effects_have_no_value` | 440 |
| `Eval.stuck_let` | 先に評価する式に値が無ければ、`let_` にも値が無い | `adr0471_i6_used_unsupported_has_no_value` | 445 |
| `Eval.stuck_force` | 同じことを `force` について示す | (結論) | 450 |
| `Eval.stuck_case` | 同じことを `case` について示す | (結論) | 453 |
| `Eval.stuck_ite` | 同じことを `ite` について示す | (結論) | 456 |
| `Evals.stuck` | 式の列のどれかに値が無ければ、列にも値が無い | (結論) | 459 |

```mermaid
flowchart TB
  subgraph axioms["公理"]
    propext["propext"]
  end
  Mimoid_bindAll_length["bindAll_length"]
  Mimoid_Eval_det["Eval.det"]
  Mimoid_Op_eval_meaningless["Op.eval_meaningless"]
  Mimoid_Eval_not_meaningless["Eval.not_meaningless"]
  Mimoid_Calls_det["Calls.det"]
  Mimoid_Evals_inv["Evals.inv"]
  Mimoid_Eval_stuck_force["Eval.stuck_force"]
  Mimoid_Eval_stuck_ite["Eval.stuck_ite"]
  Mimoid_Eval_not_unresolved["Eval.not_unresolved"]
  Mimoid_Evals_stuck["Evals.stuck"]
  Mimoid_Forces_inv["Forces.inv"]
  Mimoid_Calls_inv["Calls.inv"]
  Mimoid_Eval_inv["Eval.inv"]
  Mimoid_Eval_not_unsupported["Eval.not_unsupported"]
  Mimoid_Calls_length["Calls.length"]
  Mimoid_Eval_stuck_case["Eval.stuck_case"]
  Mimoid_Forces_det["Forces.det"]
  Mimoid_Evals_det["Evals.det"]
  Mimoid_Op_eval_unresolved["Op.eval_unresolved"]
  Mimoid_Eval_stuck_let["Eval.stuck_let"]
  propext -.-> Mimoid_bindAll_length
  propext -.-> Mimoid_Op_eval_meaningless
  propext -.-> Mimoid_Evals_inv
  propext -.-> Mimoid_Forces_inv
  propext -.-> Mimoid_Calls_inv
  propext -.-> Mimoid_Eval_inv
  propext -.-> Mimoid_Op_eval_unresolved
  Mimoid_Calls_inv --> Mimoid_Calls_det
  Mimoid_Calls_inv --> Mimoid_Eval_det
  Mimoid_Calls_length --> Mimoid_Eval_det
  Mimoid_Eval_det --> Mimoid_Calls_det
  Mimoid_Eval_det --> Mimoid_Evals_det
  Mimoid_Eval_det --> Mimoid_Forces_det
  Mimoid_Eval_inv --> Mimoid_Eval_det
  Mimoid_Eval_inv --> Mimoid_Eval_not_meaningless
  Mimoid_Eval_inv --> Mimoid_Eval_not_unresolved
  Mimoid_Eval_inv --> Mimoid_Eval_not_unsupported
  Mimoid_Eval_inv --> Mimoid_Eval_stuck_case
  Mimoid_Eval_inv --> Mimoid_Eval_stuck_force
  Mimoid_Eval_inv --> Mimoid_Eval_stuck_ite
  Mimoid_Eval_inv --> Mimoid_Eval_stuck_let
  Mimoid_Evals_inv --> Mimoid_Eval_det
  Mimoid_Evals_inv --> Mimoid_Evals_stuck
  Mimoid_Forces_inv --> Mimoid_Eval_det
  Mimoid_Op_eval_meaningless --> Mimoid_Eval_not_meaningless
  Mimoid_Op_eval_unresolved --> Mimoid_Eval_not_unresolved
  Mimoid_bindAll_length --> Mimoid_Calls_length
```

## Mimoid.Run

目的は、テストで動かす解釈器と、その値が `Eval` の値であること (I7) の証明である。
解釈器は、燃料 `n` についての構造的な再帰だけで書いた。
そのため、カーネルも解釈器を計算でき、具体的な入力での一つの実行が、そのまま `Eval` の証明になる。

| 名前 | 内容 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `Out.bind_ok` | 続きが値を返したなら、前の部分も値を返した | `step_sound` | 106 |
| `runArgs_ok` | 引数の評価が `Evals` を導く | `step_sound` | 112 |
| `step_sound` | 部分の結果が正しければ、一段の結果も正しい | (結論) | 121 |
| `run_sound` | 全ての仕事について、解釈器の値は意味の定義の値である | `forceN_sound`, `callN_sound`, `evalN_sound` | 202 |
| `evalN_sound` | I7。`evalN` が値を返せば、`Eval` が同じ値を導く | `adr0471_i7_a_run_is_a_proof` | 206 |
| `callN_sound` | I7。`callN` と `Calls` について | (結論) | 208 |
| `forceN_sound` | I7。`forceN` と `Forces` について | (結論) | 209 |

```mermaid
flowchart TB
  subgraph axioms["公理"]
    propext["propext"]
  end
  Mimoid_forceN_sound["forceN_sound"]
  Mimoid_run_sound["run_sound"]
  Mimoid_runArgs_ok["runArgs_ok"]
  Mimoid_step_sound["step_sound"]
  Mimoid_Out_bind_ok["Out.bind_ok"]
  Mimoid_callN_sound["callN_sound"]
  Mimoid_evalN_sound["evalN_sound"]
  propext -.-> Mimoid_run_sound
  propext -.-> Mimoid_runArgs_ok
  Mimoid_Out_bind_ok --> Mimoid_step_sound
  Mimoid_runArgs_ok --> Mimoid_step_sound
  Mimoid_run_sound --> Mimoid_callN_sound
  Mimoid_run_sound --> Mimoid_evalN_sound
  Mimoid_run_sound --> Mimoid_forceN_sound
```

## Mimoid.Spec

目的は、命題の三つの形と、命題が対象とするプログラムの範囲を定めることである。

| 定義 | 意味 |
| --- | --- |
| `Computes P f pre post` | 前提 `pre` を満たす全ての引数で、`f` は停止し、`post` を満たす値を返す |
| `PartiallyComputes P f pre post` | `f` が値を返すなら、その値は `post` を満たす。停止は述べない |
| `ComputesSeq P calls pre post` | 呼び出しの列が停止し、その結果の列が `post` を満たす |
| `P.Has Q` | `Q` の全ての関数が、同じ番号で `P` にもある。`mimoid-proof` は、`P.Has Prog.program` を満たす全ての `P` についての命題を検査する（[ADR 0474](adr/0474-prove-statements-for-every-program-containing-the-functions.md)） |

`calls` の一つは、関数と、引数の場所の組である。
場所 `0, 1, …` は、初めに渡した値と、その後に続く前の呼び出しの結果を、順に指す。
たとえば、二つの値を渡す `[(f, [0, 1]), (g, [2])]` は、`f` の結果で `g` を呼ぶ。

結論の定理 `Computes.partially` (47 行目) は、`Computes` から `PartiallyComputes` を導く。
I13 を使う。

```mermaid
flowchart TB
  Mimoid_Computes_partially["Computes.partially"]
```

## Mimoid.Lib

目的は、プログラムについての証明を短くし、変数と関数の番号に依存させないことである。

中心の考えは、`Stops P ρ J e Q` という「`e` は停止し、値は `Q` を満たす」という命題である。
証明は、この命題から式の部分へ、規則を一つずつ当てて進む。
tactic `mcore` は、式が次の規則を決める間、これを繰り返す。
関数の呼び出しと、分からない条件で止まる。
`mcore_call` は、呼び出す関数の中へ進んでから `mcore` を行う。
`mcore_run` は、呼び出しのたびに関数の中へ進む。
プログラムが変数 `P` のときは、仮定 `P.Has Q` を使い、`Q` の関数の中へ進む（`CallStops.enterOf`）。

`IsMap` と `IsFoldr` は、関数の一段分の性質である。
関数の番号にも、コードの形にも触れないので、`map` の形が変わっても、`mcore_call` が一段を示せれば、使う側の証明は変わらない。

定理は 40 個より多いので、役割ごとにまとめ、図には `map` と `foldr` の性質と、それらが使うものだけを描く。

| 役割 | 定理 | 内容 |
| --- | --- | --- |
| 一つの式に一つの規則 | `Stops.*`、`AllStop.*`、`CaseStops.con`、`IteStops.*`、`JumpStops.of`、`PrimStops.of`、`CloStops.clo`、`CallStops.enter`、`ForceStops.*` | 「停止して、性質を満たす」という目標を、式の部分についての目標に変える。`mcore` が使う |
| 遅延した値 | `Forces.not_delayed`、`Forces.iff`、`Lazy.*`、`instLazy*`、`ForceStops.again`、`IsList.force` | 遅延した式を、その式の値と同じに扱う |
| Lean の値との対応 | `IsInt.*`、`IsExact.*`、`IsBool.*`、`IsList.*`、`IsMaybe.*`、`IsPair.*` | 作り終えた値について、対応を示す |
| 演算 | `ofInt_tdiv`、`ofInt_tmod`、`ofNat_land`、`ofNat_lor`、`ofNat_xor`、`neg_sub_one`、`Op.eval_exactSmallVal`、`Op.eval_exactFromSmall` | 演算の結果を `BitVec` の演算に直す。条件のある演算の結果を示す |
| 文字 | `decide_char_eq` | コードポイントの比較を、文字の比較に直す |
| 定数 | `IsConst.thunk` | 型クラスの辞書のような定数を遅延した値について、定数の関数へ進む |
| 状態を渡す動作 | `IsAction.run` | 状態を受け取り、次の状態と結果の組を返す関数を使う |
| 全体のプログラム | `CallStops.enterOf` | 切れ端の関数を、全体のプログラムから引く |
| 呼び出しの列 | `SeqStops.nil`、`SeqStops.cons` | `ComputesSeq` の目標を、一つずつの呼び出しに分ける |
| リストの関数 | `IsMap.stops`、`IsFoldr.stops` | `map` と `foldr` の、型どおりの性質 |
| 性質を弱める | `CallStops.mono`、`Stops.mono`、`ForceStops.mono`、`CloStops.mono`、`ApplyStops.mono` | 得た結果を、別の性質に変える |

```mermaid
flowchart TB
  subgraph axioms["公理"]
    propext["propext"]
  end
  Mimoid_Lazy_delayRec["Lazy.delayRec"]
  Mimoid_IsFoldr_stops["IsFoldr.stops"]
  Mimoid_Lazy_delayRecForce["Lazy.delayRecForce"]
  Mimoid_Lazy_of_force["Lazy.of_force"]
  Mimoid_Lazy_delay["Lazy.delay"]
  Mimoid_IsMap_stops["IsMap.stops"]
  Mimoid_Forces_not_delayed["Forces.not_delayed"]
  Mimoid_Forces_iff["Forces.iff"]
  Mimoid_Lazy_forces["Lazy.forces"]
  Mimoid_Lazy_delayForce["Lazy.delayForce"]
  propext -.-> Mimoid_Forces_not_delayed
  Mimoid_Forces_iff --> Mimoid_Lazy_forces
  Mimoid_Forces_not_delayed --> Mimoid_Forces_iff
  Mimoid_Lazy_forces --> Mimoid_Lazy_of_force
```

## examples/TotalsProof

目的は、[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の試作の定理を、新しい名前で書き直した例である。
命題は `examples/TotalsSpec.lean` に、プログラムは `examples/Totals.hs` にある。
`languages/haskell/tests/adr0471_lean.rs` が、`mimoid-hs --proofs` でこのプログラムをビルドしながら検査する。

| 名前 | 内容 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `solve_stops` | `solve` は停止し、モデルの `totals` を計算する | `solve_ok`, `reuse_ok` | 11 |
| `solve_ok` | `TotalsSpec.Solve` の証明 | (結論) | 19 |
| `map_ok` | プログラムの `map` は `IsMap` を満たす | `movedBy_stops` | 23 |
| `movedBy_stops` | `movedBy` は停止し、各要素に距離を足す | `movedBy_ok`, `reuse_ok` | 27 |
| `movedBy_ok` | `TotalsSpec.MovedBy` の証明 | (結論) | 36 |
| `totals_moved` | モデルの性質。合計をずらすことは、始めの値をずらすことと同じである | `reuse_ok` | 42 |
| `reuse_ok` | `TotalsSpec.Reuse` の証明 | (結論) | 50 |

```mermaid
flowchart TB
  subgraph axioms["公理"]
    propext["propext"]
  end
  TotalsProof_solve_stops["solve_stops"]
  TotalsProof_movedBy_stops["movedBy_stops"]
  TotalsProof_totals_moved["totals_moved"]
  TotalsProof_solve_ok["solve_ok"]
  TotalsProof_map_ok["map_ok"]
  TotalsProof_movedBy_ok["movedBy_ok"]
  TotalsProof_reuse_ok["reuse_ok"]
  propext -.-> TotalsProof_totals_moved
  TotalsProof_map_ok --> TotalsProof_movedBy_stops
  TotalsProof_movedBy_stops --> TotalsProof_movedBy_ok
  TotalsProof_movedBy_stops --> TotalsProof_reuse_ok
  TotalsProof_solve_stops --> TotalsProof_reuse_ok
  TotalsProof_solve_stops --> TotalsProof_solve_ok
  TotalsProof_totals_moved --> TotalsProof_reuse_ok
```

## examples/golem/NestedKagiProof

目的は、golem の実際の関数 `Golem.Layout.NestedKagi.shortKagi` についての証明である ([ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の A7)。
命題は `examples/golem/NestedKagiSpec.lean` に、golem から写した `NestedKagi.hs` は `examples/golem/Golem/Layout/` にある。
`languages/haskell/tests/adr0471_lean.rs` が、`shortKagi` を使うプログラムをビルドしながら検査する。
`shortKagi` から到達する関数は 190 個である。

`shortKagi` は引数の無い形で定義されている。
そのため命題は、`shortKagi` が停止して関数を返し、その関数が全ての有限の文字の列で停止することを述べる。
`mimoid-hs` は、`NestedKagi.hs` だけをコンパイルすると、引数を一つ取る入口をこの関数に足す。
命題と証明は、ほかのモジュールから使うプログラムでの形についてのものである。

定理は、`P.Has program` を満たす全ての `P` について述べる。
入力のリストの、遅延した部分が `program` に無い関数を呼んでも、定理は成り立つ。

文字は Lean の `Char` で表す。
Haskell の `Char` にあるサロゲートのコードポイントは、Lean の `Char` に無いので、命題の範囲に入らない。

| 名前 | 内容 | 使われる先 | 行 |
| --- | --- | --- | --- |
| `traverse_ok` | リストの `traverse` は、状態を渡す動作の列を、`mapAccumL` と同じ一つの動作にする | `mapAccumL_ok` | 16 |
| `mapAccumL_ok` | プログラムの `mapAccumL` は `IsMapAccumL` を満たす | `shortKagi_ok` | 47 |
| `mapAccumL_step` | モデルは、一文字の規則の `mapAccumL` である | `shortKagi_ok` | 65 |
| `compare_ne` | 違う文字の比較は偽になる | `shortKagi_ok` | 71 |
| `shortKagi_ok` | `ShortKagi` の証明。`shortKagi` は停止し、モデルと同じ列を返す | `onlyKagi_ok` | 78 |
| `short_is_kagi` | モデルの性質。一文字の規則で short になるのは、かぎ括弧だけである | `shortFrom_only_kagi` | 141 |
| `shortFrom_only_kagi` | モデルの性質。長さは入力と同じで、short になるのはかぎ括弧だけである | `onlyKagi_ok` | 152 |
| `onlyKagi_ok` | `OnlyKagi` の証明 | (結論) | 162 |

```mermaid
flowchart TB
  subgraph axioms["公理"]
    propext["propext"]
  end
  NestedKagiProof_shortFrom_only_kagi["shortFrom_only_kagi"]
  NestedKagiProof_mapAccumL_ok["mapAccumL_ok"]
  NestedKagiProof_compare_ne["compare_ne"]
  NestedKagiProof_traverse_ok["traverse_ok"]
  NestedKagiProof_shortKagi_ok["shortKagi_ok"]
  NestedKagiProof_mapAccumL_step["mapAccumL_step"]
  NestedKagiProof_onlyKagi_ok["onlyKagi_ok"]
  NestedKagiProof_short_is_kagi["short_is_kagi"]
  propext -.-> NestedKagiProof_mapAccumL_step
  propext -.-> NestedKagiProof_short_is_kagi
  NestedKagiProof_compare_ne --> NestedKagiProof_shortKagi_ok
  NestedKagiProof_mapAccumL_ok --> NestedKagiProof_shortKagi_ok
  NestedKagiProof_mapAccumL_step --> NestedKagiProof_shortKagi_ok
  NestedKagiProof_shortFrom_only_kagi --> NestedKagiProof_onlyKagi_ok
  NestedKagiProof_shortKagi_ok --> NestedKagiProof_onlyKagi_ok
  NestedKagiProof_short_is_kagi --> NestedKagiProof_shortFrom_only_kagi
  NestedKagiProof_traverse_ok --> NestedKagiProof_mapAccumL_ok
```

## テスト

`tests/` の定理は結論だけで、ほかから使われない。

| ファイル | 示すこと |
| --- | --- |
| `tests/Ops.lean` | 境界の入力での演算の値 (I7)、意味なしの式が値を持たないこと (I6)、値が一つであること (I13) |
| `tests/Folds.lean` | Haskell の `foldr`、`Integer`、`Maybe`、組、条件を使う四つの関数の証明 |
| `tests/Library.lean` | 知らない条件の場合分け、引数の足りない呼び出し、`assume`、書き出したプログラムに無い関数を受け取る `map` の証明 |
| `tests/Totals.lean` | 定理は無い。[ADR 0471](adr/0471-check-lean-proofs-about-mcore-at-compile-time.md) の六組の入力で、解釈器とモデルの結果が同じことを `#guard` で確かめる |

`Ops`、`Folds`、`Library` は `crates/mimoid-proof/src/formal.rs` が、`Totals` は `languages/haskell/tests/adr0471_lean.rs` が検査する。
後者は、`solve` の足し算を引き算に変えたプログラムと、`shortKagi` の括弧の対を変えたプログラムで、証明が通らないことも確かめる。

## `sorry` の位置と感染

`sorry`、`admit`、`sorryAx` は無い。
感染した定理も無い。

## 未確認の範囲

- 機械に合わせた別の命令の選び方 (定数との足し算、比較と分岐の組、SIMD) は読んでいない。
- 正確な整数のライブラリの関数と、null の文字列の出どころは読んでいない。
- サロゲートの文字を含む入力での `shortKagi` は、命題の範囲に入らない。
