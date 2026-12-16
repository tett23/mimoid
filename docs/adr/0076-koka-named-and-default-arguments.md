# ADR 0076: Koka の名前付き引数、既定値および構築子への引数適用

Status: proposed

## 文脈

Koka の関数呼び出しと構築子呼び出しでは、暗黙の引数（`?name = ...`）だけでなく、通常の仮引数と既定値付き仮引数に対しても `name = expr` の形で名前付き引数を渡せる。
さらにデータ型と構造体の構築子（`Component(tag: string, children: html-children = SelfClosing, ...)` や `Page(page-title: string, ...)`）も、関数と同じく仮引数の名前による指定と既定値の省略ができる。

しかし現在の mimoid の Koka フロントエンド（[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) と [ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)）では、呼び出しの引数を解析する `args` が `?` で始まらない名前付き引数 `name = expr` を切り捨て、無名の位置引数として扱う。
型の側でも、`param_ty` が暗黙の引数（`?name`）と既定値付き仮引数（`?=name`）だけに印を付け、通常の名前付き仮引数の名前を落とすうえ、`assign_args` は `=name` と `name` を一致させない。
加えて、データ構築子の型と下ろしは仮引数の名前と `DefaultExpr` を保持せず、`Found::Ctor` は常に位置引数だけを受ける。
この欠落のため、`koka-community/html`（`core-components.kk` 22 行の `classcomponent("a", classes=classes)` や `layout.kk` 22 行の `Page(page-title = ...)`）、`koka-community/reactives`（`reactives.kk` 341 行の `new-reactive(..., name = name, auto-reset = auto-reset)`）、`HeikoRibberink/koka-ui`（`hlib/ds/matrix.kk` 122 行の `foldl(s, i = 0)`）がいずれも ``no overload of ...`` エラーで止まる。

この ADR では、通常の仮引数の名前を型表現へ統一して記録し、本家の仕様どおり「名前付き引数を先に割り当ててから残りの位置引数を割り当てる」手順を関数と構築子の両方に適用する。

## 調査した事項

`tett23/mimoid`（`2ef63cc`）の Koka フロントエンドを調べた。
構文規則 `languages/koka/grammar/Koka.hpeg` は、すでに通常の仮引数と構築子仮引数の両方について名前、既定値（`DefaultExpr`）、および呼び出し引数（`Argument <- (IdCon / T<WildcardTok>) SC<Eq>(n) Expr(n)`）を受理する。
下ろし `languages/koka/src/lower.rs` の `extract_applier_args`（2335-2354 行）は `Argument` の `Expr` をすでに取り出すため、名前付き引数の式自体は値リストに含まれている。
また `lower_defaults`（1033-1053 行）は関数の `Parameter` に対して `default_symbol(sym, p)` の補助関数を生成し、`lower_koka_call`（2154-2176 行）は `Plan::Call` の `Arg::Given(i)` と `Arg::Default(p)` に従って引数を並べ替える。

一方、`languages/koka/src/typeck.rs` の型検査器では 4 か所が不足していた。
`param_ty`（348-356 行）は通常の仮引数の名前を落として素の型を返し、`args`（2510-2523 行）は `strip_prefix('?')` が真の引数しか名前を保持しない。
`assign_args`（2971-3019 行）は仮引数名と引数名を素の文字列で比較するため `=name` 付きの既定値仮引数と `name = expr` が一致しない。
さらに `ctor_types`（644-656 行）と `Found::Ctor`（1669-1678 行）および `lower.rs` の構築子下ろしは、構築子の `ConBinder` が持つ仮引数名と `DefaultExpr` を使わない。

本家 koka-lang/koka（`6ae3355`）の `src/Type/Infer.hs`（2336-2420 行）の `matchParameters` を調べた。
本家は `matchNamed` で名前付き引数を先に仮引数スロットへ割り当てて消費し、残った空きスロットに対して `matchFixed` で位置引数を左から当て、最後に `matchRest` で残る未割り当ての仮引数がすべて省略可能（既定値または暗黙の引数）であることを確かめる。
これにより `classcomponent("a", classes=classes) { ... }` のように途中で名前付き引数を挟んで後ろにブロック引数が続く場合も、名前付き引数 `classes` が先に消費され、位置引数 `"a"` と `{ ... }` がそれぞれ `name` と `build-tree` に割り当てられる。

## 実装すること

### 仮引数名と省略可能印の統一表現

`languages/koka/src/typeck.rs` の `param_ty` と `split_fun` で、関数と構築子の仮引数を次の 3 種類の接頭辞で表現する。

1. 暗黙の仮引数 `?name : T` は従来どおり `?name`（`split_fun` は `Some("name")`）で表す。
2. 既定値付き仮引数 `name : T = expr` は従来どおり `?=name`（`split_fun` は `Some("=name")`）で表す。
3. 名前付きの必須仮引数 `name : T` は `?:name`（`split_fun` は `Some(":name")`）で表し、無名または `_` の仮引数は素の型（`None`）のままとする。

`is_implicit` は接頭辞 `=` も `:` も持たない `Some` のみを真とし、`is_optional` は `=` で始まるもの、`param_raw_name` は先頭の `=` と `:` を除いた素の仮引数名を返す。
`explicit_fun` は `is_implicit` と `is_optional` の仮引数だけを除いて必須の明示仮引数を素の型として残し、関数を値として渡すときの単一化を妨げない。
局所関数呼び出し（`Found::Local`）やクロージャ呼び出し（`Applier`）で明示パラメータの位置引数だけを渡す場合も、同じ正規化で `:name` を外して単一化する。

### 名前付き引数の割り当て規則

`args`（2510 行）は `?` 付きの名前付き引数 `?name = expr` を `Some("?name")`、通常の名前付き引数 `name = expr` を `Some(name)` として記録する。
`assign_args` は、すべての名前付き引数を先に割り当て、次に位置引数を残りの空きスロットへ割り当てる。
名前が `?` で始まる引数は `is_implicit` かつ `param_raw_name` が一致する仮引数だけに割り当て、`?` が無い引数は暗黙でない一致仮引数を優先して探し、無ければ `param_raw_name` が一致する暗黙の仮引数に割り当てる。
同じ仮引数スロットへ二重に割り当てられた場合と、存在しない仮引数名が指定された場合は `None` を返して適合しない候補として扱う。
既定値式 `DefaultExpr` を持ち型注釈を持たない仮引数（`auto-reset = False` など）については、`check_fun_body` で既定値式の型を仮引数の型へ単一化して推論の欠落を防ぐ。

### 構築子の仮引数名と既定値の下ろし

`ctor_types` は各 `ConBinder` の `ParamType -> ParamId` と `DefaultExpr` を読み取り、関数と同じ `param_ty` を使って構築子の型を作る。
`Found::Ctor` が引数を伴って呼ばれた場合（`split_fun(&t)` が得られる場合）は `assign_args` で名前付き引数と位置引数と既定値を割り当て、適合すれば `Plan::Call` を記録する。
`lower_program` と標準ライブラリ下ろしでは、各構築子の `DefaultExpr` を持つフィールド `p` について `default_symbol(&ctor_sym, p)` の補助関数を生成する。
`lower_koka_call` が構築子 `Resolved::Ctor` を下ろすとき、同じノードに `Plan::Call` があればその順序と `Arg::Default(p)` に従って引数列を組み、`MakeCon`（`make_con`）を組み立てる。

## 実装しないこと

- 関数型注釈 `(x : int) -> int` の中に書かれたパラメータ名による名前付き呼び出しの並べ替え（関数値の型比較では従来どおり名前を無視する）。
- 暗黙の仮引数の探索深さや優先順位の変更（[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md) の規則をそのまま保つ）。
- 既定値式から他の仮引数を参照する依存デフォルト式の展開（構築子と公開関数の既定値は従来の `lower_defaults` と同じく空環境で下ろす）。

## 不変条件

- `I1`: `?` 無しの名前付き引数 `name = expr` は順序を問わず対応する仮引数に割り当てられ、残りの位置引数はそれ以外の未割り当て仮引数へ左から順に渡される。
- `I2`: 既定値付き仮引数を省略した場合は定義側の `default_symbol` が呼ばれ、明示または名前付きで与えた場合は与えた式が使われる。
- `I3`: 構築子宣言のフィールド名と既定値は関数と同じく名前付き指定と省略を受け付け、正しいフィールド順で `MakeCon` に渡される。
- `I4`: 通常の名前付き仮引数を持つ関数を無名関数型 `(A) -> B` が期待される位置（高階関数や暗黙の引数）へ渡しても、`?:name` によって単一化が失敗しない。
- `I5`: 存在しない仮引数名や同一仮引数への二重指定はコンパイルエラーになり、誤った割り当てを出さない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `fun f(a : string, b : () -> string, c : string = "def")` を `f("hi", c = "ok") { a }` で呼ぶ | `"hi:ok"` が出力される | `I1`, `I2` |
| 上の `f` で `c` を省略し `f("hi") { "nil" }` を呼ぶ | 既定値 `"def"` が使われ `"hi:def"` が出力される | `I2` |
| `struct cfg(x : int, label : string = "base", y : int = 10)` を `Cfg(label = "top", 3)` で作る | フィールド順 `(3, "top", 10)` の構築子が作られ出力が一致する | `I3` |
| `fun inc(n : int) : int { n + 1 }` を `[1, 2].map(inc)` に渡す | `[2, 3]` が出力される | `I4` |
| 上の `f` を `f("hi", unknown = "x") { "a" }` または `f("a", a = "b") { "c" }` で呼ぶ | ``no overload of `f` `` のコンパイルエラーになる | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行に対するテスト（`languages/koka/tests/adr0076.rs`）がネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/koka` 全テストと Clippy（`-D warnings`）がエラーなく通る。
- `A3`: `koka-community/html`、`koka-community/reactives`、`HeikoRibberink/koka-ui` を再実行し、いずれも名前付き引数と構築子既定値の不足によるエラーが解消されていることを確かめる。

## テスト設計

`languages/koka/tests/adr0076.rs` に、境界の表の各行に対応するテスト `adr0076_i1_...` から `adr0076_i5_...` を先に書き、失敗を確かめてから実装する。
値を出力するテストは `assert_e2e_wasm_and_native` でネイティブと Wasm の両方で検証する。

## トレードオフ

名前付き仮引数の表を `NameEnv` へ別テーブル（`%params:sym` のような追加入口）として書き出す設計も考えられる。
しかし既存の型表現 `Ty` はすでに `split_fun` と `explicit_fun` を介して `?name` と `?=name` を 1 本のシグネチャへエンコードしており、`?:name` を並べるだけで `NameEnv` のスキーマ変更もシリアライズ形式の追加も要らずにすべての局所関数、多相関数、構築子を一律に扱える。
Koka の通常の仮引数はほぼすべてに名前が付くため、関数値比較（`explicit_fun` と `Found::Local`）の境界で `?:name` を確実に剥ぐ一点だけを守れば単純さと保守性が高い。

## 参考文献

- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)
- koka-lang/koka `6ae3355` の `src/Type/Infer.hs`（2336-2420 行の `matchParameters`）
- 調べた版: tett23/mimoid `2ef63cc` の `languages/koka/src/typeck.rs`（348-386 行、644-656 行、1669-1678 行、2510-2523 行、2971-3019 行）、`languages/koka/src/lower.rs`（1033-1053 行、2154-2246 行、2335-2354 行）
- 調べたライブラリ: `koka-community/html`（`html/core-components.kk:22`, `html/html-builder.kk:13`, `html/layout.kk:22`）、`koka-community/reactives`（`reactives/reactives.kk:341,368`）、`HeikoRibberink/koka-ui`（`hlib/ds/matrix.kk:122`, `hlib/ext/vector.kk:5`）
