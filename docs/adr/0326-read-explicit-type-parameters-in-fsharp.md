# ADR 0326: F# の束縛とメンバーに書いた型引数を読む

Status: accepted-pending {"depends":["docs/adr/0303-infer-types-in-the-fsharp-frontend.md"]}

## 文脈

F# では、最上位の束縛とメンバーに、型引数を書ける。

```fsharp
let twice<'T> (f: 'T -> 'T) (x: 'T) = f (f x)
let none<'T> : 'T list = []
```

`mimoid-fsharp` は、この形を下ろせない。
束縛は `` unsupported declaration `Binding` `` の誤りになる。
メンバーでは、引数の `(x: 'T)` をメンバーの名前と取り違え、原因と違う文面の誤りになる。

[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) は、頭を読めない束縛を誤りにし、足りない下ろしは後の ADR で足すとした。
この ADR は、型引数を書いた束縛とメンバーの下ろしを足す。

## 調査した事項

調査は 2026-12-25 に行った。
正しい結果は、.NET SDK 8.0.428 で `net8.0` 向けにビルドした実行形式の出力である。
今の結果は、`cadc38e1` の `mimoid-fsharp` を、aarch64 の macOS で動かしたものである。
行番号は `c31dc743` のものである。

### 今の動き

| プログラム | .NET | mimoid |
| --- | --- | --- |
| `let twice<'T> (f: 'T -> 'T) (x: 'T) = f (f x)` | 動く | `` unsupported declaration `Binding` `` |
| 制約を書いた `let inline add< ^T when ^T: (static member (+): …)> …` | 動く | 同じ誤り |
| 値の `let none<'T> : 'T list = []` | 動く | 同じ誤り |
| `member _.Id<'T>(x: 'T) = x` | 動く | `` unresolved name `x` `` |
| 型引数を書かない定義を、`twice<int> f 1` と呼ぶ | 動く（警告 `FS0686`） | 動く |
| 関数の中の `let twice<'T> …` | 誤り `FS0665` | `` unresolved name `x` `` |

20 個のライブラリの 2,309 ファイルを一つずつコンパイルすると、少なくとも 13 ファイルが、`` unsupported declaration `Binding` `` で止まる。
この数は、`45a003ec` と `cadc38e1` で誤りの文面が変わった 280 ファイルの中で数えた。
場所を記録した 3 ファイルは、どれも型引数を書いた関数で止まっていた。

数の合わない型引数（二つの型引数を持つ関数への `f<int>`）を .NET がどう扱うかは、確かめていない。

### 原因

文法は、この形を正しく読む。
`grammar/FSharp.hpeg:546` の `PatternApp` は、名前、型引数、引数を、この順に子として持つ。

下ろしは、名前を `PatternHead` の子から取る。
型引数を書いた形には `PatternHead` が無いので、次の所が名前を見つけられない。

| 場所（`languages/fsharp/src/lower.rs`） | 結果 |
| --- | --- |
| `is_fn_binding`（5622 行） | 関数でないとみなす |
| `parse_binding_head`（6076 行） | `None` を返し、呼ぶ側が誤りにする |
| `parse_member_binding_head`（5847 行） | 初めの引数を、メンバーの名前にする |

### 値を計算する回数

型引数を書いた値は、参照するたびに計算する。
`let made<'T> = (printfn "made"; ([]: 'T list))` を二度参照すると、.NET は `made` を二度書いた。
F# の言語仕様も、これを型関数（type function）と呼び、初期化の対象にしない[^init]。

## 実装すること

### 1. 頭の読みかた

束縛とメンバーの頭を読む関数を一つにまとめる。
この関数は、`PatternHead` のある形と、型引数を書いた形の両方から、名前、型引数、引数を返す。
調査の表の三つの関数と、型検査で束縛の名前を取る所は、この関数を使う。

引数が一つ以上あれば関数、無ければ値とする。
型引数だけを持つ束縛は、値である。

### 2. 型引数

型検査は、書いた型引数の名前を、その定義の型の変数として登録してから、注釈と本体を読む。
定義の型は、書いた順に型引数を並べて持つ。

呼ぶ側が `f<int, string>` と書いたときは、書いた型を、この順に当てる。
`_` は、推論に任せる。
数が合わなければ、誤りにする。

```text
Main.fs:7:18: `swap` takes 2 type arguments, but 1 is written
```

定義に型引数を書かない関数を `twice<int>` と呼ぶ形は、今と同じく受け付ける。

制約（`when` の後）は読み飛ばす。
mimoid の推論は、型の誤りを報告しないからである（[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md)）。

### 3. 値

型引数を書いた値は、引数の無い関数に下ろす。
参照するたびに計算する。
[ADR 0316](0316-assign-through-mutable-fields.md) の 6 節も、型の変数を持つ値を、一度だけ計算する値から除いている。

### 4. 関数の中の束縛

関数の中の束縛に型引数を書いた形は、F# でも誤りである。
次の文面の誤りにする。

```text
Main.fs:4:9: explicit type parameters are only allowed on the bindings of a module and on members
```

### 5. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) | 頭を読めない F# の `let` を誤りにすること | 補う。型引数を書いた頭は読めるようになる |
| [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) | 定義の型の推論 | 補う。書いた型引数を、書いた順に使う |

### 6. 文書

[仕様](../specifications.md)の F# の節に、型引数を書ける所と、値を計算する回数を書く。

## 実装しないこと

- 制約が満たされているかの検査。
- `[<RequiresExplicitTypeArguments>]` の検査。
- `typeof<'T>` など、実行時の型を使う式。
- 型引数で多重定義を選ぶこと。

## 型とデータ構造

```rust
/// 束縛かメンバーの頭。
struct BindingHead<'a> {
    /// 演算子と能動パターンは、今と同じ名前にする。メンバーは `x.Id` のまま持つ。
    name: String,
    /// 書いた型引数。`'` と `^` を除く。
    type_params: Vec<String>,
    params: Vec<&'a CstNode>,
}

fn binding_head(b: &CstNode) -> Option<BindingHead<'_>>;
```

## 不変条件

- `I1`: 型引数を書いた関数とメンバーは、型引数を書かない同じ定義と、同じ結果になる。
- `I2`: 呼ぶ側に書いた型は、定義に書いた型引数に、書いた順に当たる。
- `I3`: 型引数を書いた値は、参照するたびに計算する。
- `I4`: 型引数を書けない所に書いた形と、数の合わない形は、コンパイルの誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 型引数が一つの `twice<'T>`、二つの `swap<'a, 'b>` | 正しい値 | `I1` |
| `rec`、`inline`、`private`、`and`、制約を付けた形 | 正しい値 | `I1` |
| `member _.Id<'T>(x: 'T)`、`static member Two<'T>(x: 'T)` | 正しい値 | `I1` |
| `swap<int, string>`、`swap<_, string>` の結果の `%A` | 書いた型の文字列 | `I2` |
| `count<string> []` | `0` | `I2` |
| `made<'T>` を二度参照する | 二度計算する | `I3` |
| 引数の無い `none<'T>` に要素を足す | 長さ 1 のリスト | `I3` |
| 関数の中の `let f<'T> x = x` | 4 節の誤り | `I4` |
| `swap<int>` | 2 節の誤り | `I4` |

## 受けいれ条件

- `A1`: 不変条件の表のプログラムが、ネイティブと wasm で、.NET 8.0.428 と同じ出力になる。誤りの行は、表の誤りになる。
- `A2`: 今の F# の試験が、全て通る。
- `A3`: 20 個のライブラリを一つずつコンパイルして、型引数を書いた束縛で止まるファイルが無い。通るファイルの数を、変更の前後で記録する。

## テスト設計

試験は `languages/fsharp/tests/adr0326.rs` に置く。

| 名前 | 内容 |
| --- | --- |
| `adr0326_i1_functions_and_members_with_type_parameters` | 表の `I1` の行 |
| `adr0326_i2_written_types_apply_in_order` | 表の `I2` の行 |
| `adr0326_i3_values_with_type_parameters_run_each_time` | 表の `I3` の行 |
| `adr0326_i4_misplaced_type_parameters_are_errors` | 表の `I4` の行 |

`A3` は、CI の一時の workflow で一度だけ計る。

## トレードオフ

文法を変えて `PatternHead` に型引数を含める案もある。
この案では、下ろしの三つの関数は変えずに済む。
しかし、名前の文字列に `<'T>` が混ざるので、名前を使う全ての所で取り除く必要がある。
また、同じ `PatternApp` を使う `match` のパターンの構文木も変わる。
そのため、文法は変えず、頭を読む関数を一つにまとめる。

## 参考文献

[^init]: F# Language Specification, "Execution of Static Initializers". [fsharp/fslang-spec](https://github.com/fsharp/fslang-spec) の `79b7053c`、`spec/program-structure-and-execution.md`
