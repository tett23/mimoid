# ADR 0324: F# の型を、名前と型引数の数で区別する

Status: accepted-pending {"depends":["docs/adr/0303-infer-types-in-the-fsharp-frontend.md"]}

## 文脈

F# では、名前が同じでも、型引数の数が違えば別の型になる。
`type Box` と `type Box<'T>` は、一つのモジュールに並べて書ける。
.NET の `Task` と `Task<'T>` のように、ライブラリではよく使う形である。

`mimoid-fsharp` は、型を名前だけで見分ける。
そのため、後の宣言が前の宣言を上書きし、前の型のメンバーを呼ぶと後の型のメンバーが動く。
コンパイルは成功し、文面は出ない。
片方がもう片方を継ぐときは、コンパイラがスタックをあふれさせて異常終了する。

誤った結果を先に止めるため、この形を誤りにする変更を別に用意した（枝 `fix/fsharp-same-name-types` の `948a1f44`）。
しかし、正しい F# のプログラムが誤りになるので、それだけでは足りない。
この ADR は、二つの型を正しく区別する方法を決める。

## 調査した事項

調査は 2026-12-25 に行った。
正しい結果は、.NET SDK 8.0.428 で `net8.0` 向けにビルドした実行形式の出力である。
今の結果は、`16097bc5`（x86_64 の Linux）と `cadc38e1`（aarch64 の macOS）の `mimoid-fsharp` のものである。
二つの版の `languages/fsharp/src` は同じである。
行番号は `c31dc743` のものである。

### 今の動き

| プログラム | .NET | mimoid |
| --- | --- | --- |
| レコードの `Box` と `Box<'T>` が、それぞれ `Show` を持つ | `plain generic` | `generic generic` |
| それぞれが静的メンバー `Name` を持つ | `plain generic` | `generic generic` |
| クラスの `Box()` と `Box<'T>()` が、それぞれ `Get` を持つ | `1 2` | `2 2` |
| 二つの型を別のファイルに置く | `plain generic` | リンクの誤り `conflicting function definition 'N__Box__Show'` |
| `ICommand` と、それを継ぐ `ICommand<'T>` | 動く | コンパイラのスタックがあふれる |
| 欄を読むだけの `Box` と `Box<'T>` | `1 2` | `1 2` |
| `type Box with …` と `type Box<'T> with …` | `1 b` | `1 b` |
| `type Pair = Pair<int, string>` | `1 2` | `1 2` |
| 利用者の `Result` と、標準の `Result<int, string>` | `1 2` | `1 2` |

スタックのあふれは、20 個のライブラリの 2,309 ファイルを一つずつコンパイルした比べで、4 ファイルに起きた。
WebSharper の `Commands.fs`、Bolero の `Components.fs`、Deedle の `VirtualVector.fs`、Avalonia.FuncUI の `Types.fs` である。
どれも、同じ名前の型を継ぐ宣言を持つ。

同じ名前で型引数の数が違う宣言は、同じライブラリの多くて 59 ファイルにある。
正規表現で数えたので、別のモジュールにある同じ名前の型も含む。

### 原因

型を名前だけで引く所は、型検査と下ろしの両方にある。

| 場所（`languages/fsharp/src/`） | 鍵 |
| --- | --- |
| `declare`（`typeck/decls.rs:263`） | モジュールの名前と型の名前 |
| `find_type`（`typeck/patterns.rs:72`） | 同じ |
| `register_type_defn`（`lower.rs:1451`）の `type_infos`、`known_ctors`、構築子とメンバーの記号 | 型の名前 |
| `extract_named_type`（`lower.rs:5932`）が作る、値の型の名前 | 注釈の文字列の、最後の名前 |

別のファイルの型も、名前だけで一つにまとめる。
`languages/common/src/names.rs` の `NameEnv::from_interfaces` が、同じ名前の型のメンバーを足し合わせるからである。

継ぐときのスタックのあふれは、`member_type`（`typeck/exprs.rs:1400`）で起きる。
後の宣言が前の宣言を上書きすると、`inherit ICommand` の先が自分自身になる。
メンバーが見つからないと基底を見るので、同じ型を終わりなくたどる。

`extract_named_type` は、モジュールの名前も落とす。
`module B` の `Box<'T>` のメンバーを、外から `x: B.Box<int>` の注釈を通して呼ぶと、`unresolved name` の誤りになる。

### F# の決まり

型の名前からどの型を選ぶかは、名前を書いた所で変わる。
型引数の数が書いてあれば、それに合う型を選ぶ[^types]。
注釈では、数は必ず決まり、何も書かなければ `0` である。

式の中で型引数を書かないときの決まりは、次のとおりである[^exprs]。

1. 型引数を持たない型があれば、それを選ぶ。
2. 無ければ、型引数を持つ型が一つだけのときに、それを選ぶ。
3. どちらでもなければ、誤りにする。

.NET でも、このとおりになった。
`Pair<'T>` と `Pair<'T, 'U>` だけがあるときの `Pair.Name` と、`C<'T>` と `C<'T, 'U>` だけがあるときの `C()` は、誤り `FS1124` になった。
mimoid は、どちらも後の宣言を選んで動く。

パターンの `Shape.Dot` は、式と違う選びかたをする。
`Shape` と `Shape<'T>` が同じ名前の場合を持つとき、パターンの `Shape.Dot` は、後に宣言した型のものになった。
宣言の順を入れ替えると、選ばれる型も入れ替わった。
同じプログラムの式の `Shape.Line 1` は、宣言の順によらず `Shape` のものになった。
後に宣言した型がその場合を持たないときの選びかたは、確かめていない。

## 実装すること

### 1. 型の鍵

型の鍵は、モジュールの名前、型の名前、型引数の数の組にする。
文字列で持つときは、型引数が一つ以上の型の名前に、`` `1 `` のように数を付ける。
`Box` は `Box`、`Box<'T>` は ``Box`1``、`Pair<'T, 'U>` は ``Pair`2`` になる。

数は、同じ名前の型がほかに無くても付ける。
ファイルは別々に下ろすので、一つのファイルを見ただけでは、ほかのファイルに同じ名前の型があるか分からないからである。

型引数の数には、測定の単位の引数も数える。

### 2. 鍵を使う所

次の全てを、1 節の鍵で引く。

| 所 | 変えること |
| --- | --- |
| 型検査の型の表 | `declare` と `find_type` が、鍵を作り、鍵で引く |
| 下ろしの `type_infos`、`RecordDef`、`ModuleEntry::type_infos` | 鍵で登録する。ほかのファイルとまとめるときも、鍵が同じものだけをまとめる |
| 構築子、レコード、メンバー、仮想テーブルの記号とタグ | 鍵から作る |
| 判別共用体の場合の `型.場合` の名前 | 名前ごとに、候補の型を宣言の順に持つ |

表示する文字列には、数を出さない。
`%A` と `%O` は、今と同じ名前を書く。

### 3. 名前から型を選ぶ

名前を書いた所ごとに、次のように選ぶ。

| 所 | 選びかた |
| --- | --- |
| 注釈、`:?`、`:>`、`inherit`、`interface`、`new`、型の別名の右辺 | 書いた型引数の数に合う型。書かなければ `0`。`_` も一つと数える |
| `type T<…> with` | 宣言に書いた型引数の数に合う型 |
| 式の `T.M`、`T(…)`、`T.場合` で、型引数を書いたもの | その数に合う型 |
| 同じもので、型引数を書かないもの | 調査の節の三つの決まり |
| パターンの `T.場合` で、型引数を書かないもの | その場合を持つ、最も後に宣言した型 |

`new T(…)` で型引数を書かないときは、式の `T(…)` と同じ決まりにする。

どの型か決まらないときの誤りは、次の文面にする。

```text
Main.fs:5:18: ambiguous type `Pair`: write the type arguments, as in `Pair<_>`
```

標準の型も、同じ決まりで見分ける。
利用者が型引数の無い `Result` を宣言しても、`Result<int, string>` は標準の型を指す。

### 4. 値の型

下ろしは、値の型を、注釈の文字列ではなく、型の鍵で持つ。
注釈は、`find_type` と同じ決まりで鍵にする。
注釈が無いときは、[ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) の推論が出した型の鍵を使う。

これにより、`x: B.Box<int>` のメンバーも、`B` の外から呼べる。

### 5. 誤りにする変更との関係

この ADR を実装するときに、同じ名前の型を誤りにする変更（文脈の節の `948a1f44`）を取り除く。
`TypeTable` の `same_names` と、その文面も無くす。

### 6. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) | 記号を、モジュールの名前と定義の名前から作ること | 補う。F# の型では、型引数の数も使う |
| [ADR 0080](0080-fsharp-types-members-ce-fsi-and-syntax.md) | 型とメンバーを名前で引く表 | 補う。鍵を変える |
| [ADR 0303](0303-infer-types-in-the-fsharp-frontend.md) | 推論の型の表 | 補う。鍵を変える |

### 7. 文書

[仕様](../specifications.md)の F# の節に、型の区別と、名前から型を選ぶ決まりを書く。
同じ名前の型を誤りにする段落は消す。

## 実装しないこと

- 基底クラスとインターフェースの実装。`ICommand<'T>` が `ICommand` を継ぐ宣言は、スタックをあふれさせずに、今の誤り `unsupported member of a type: a base class` になる。
- 型引数の数が同じ、同じ名前の型。F# でも誤りである。
- 同じ名前の、数の違うメンバー（多重定義）。
- 循環した継承の検査。
- ほかの言語のフロントエンド。同じ名前の型を並べて書けるかは、調べていない。

## 型とデータ構造

```rust
/// 型の鍵。`dotted` は ``N.Box`1`` の形にする。
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct TypeKey {
    module: ModulePath,
    name: String,
    params: usize,
}

/// 名前を書いた所で分かっている、型引数の数。
enum TypeArgs {
    /// 型として書いた。
    Exact(usize),
    /// 式の中で、型引数を書かなかった。
    Expression,
    /// パターンの `T.場合` で、型引数を書かなかった。
    Pattern,
}

enum FoundType {
    One(TypeKey),
    None,
    /// 型引数を書かないと決まらない。
    Ambiguous,
}

fn find_type(&self, path: &[String], args: TypeArgs) -> FoundType;
```

## 不変条件

- `I1`: 型引数の数が違う二つの型の、欄、場合、メンバー、タグは、同じ名前でも混ざらない。
- `I2`: 二つの型を一つのファイルに置いても、別のファイルに置いても、結果は同じである。
- `I3`: 型として書いた名前は、型引数の数が合う型だけを指す。
- `I4`: 式の中で型引数を書かない名前は、型引数の無い型、ただ一つの型引数を持つ型の順に選び、どちらでもなければ誤りになる。
- `I5`: パターンの `T.場合` は、その場合を持つ、最も後に宣言した型を指す。
- `I6`: 同じ名前の型と、別のモジュールの型を指す注釈の、どちらも無いプログラムの出力は、この変更の前後で同じである。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Box` と `Box<'T>` の、同じ名前のインスタンスメンバーと静的メンバー | それぞれの結果 | `I1` |
| 同じ名前の場合を持つ `Shape` と `Shape<'T>` の値を、`:?` で見分ける | それぞれの枝。型が決まらなければ、今の誤り | `I1` |
| 二つの型を、同じ名前空間の二つのファイルに置く | `I1` の行と同じ結果 | `I2` |
| `type Pair = Pair<int, string>` を含む、引数が 0、1、2 個の `Pair` | それぞれの型 | `I3` |
| 利用者の `Result` と、標準の `Result<int, string>` | それぞれの型 | `I3` |
| 別のモジュールの型を指す `x: B.Box<int>` のメンバー | 呼べる | `I3` |
| `Box` と `Box<'T>` があるときの `Box.Name` | `Box` のもの | `I4` |
| `Box<'T>` だけがあるときの `Box.Make 3` | 動く | `I4` |
| `Pair<'T>` と `Pair<'T, 'U>` だけがあるときの `Pair.Name` | 誤り | `I4` |
| `Shape`、`Shape<'T>` の順の宣言と、逆の順の宣言での、パターンの `Shape.Dot` | 後の型のもの | `I5` |
| `I<'T>` が `I` を継ぐ | `unsupported member of a type: a base class`。異常終了しない | `I3` |
| 今の F# の試験 | 同じ出力 | `I6` |

## 受けいれ条件

- `A1`: 不変条件の表のプログラムが、ネイティブと wasm で、.NET 8.0.428 と同じ出力になる。誤りの行は、表の誤りになる。
- `A2`: 今の F# の試験が、同じ名前の型を誤りと期待するものを除いて、全て通る。
- `A3`: 20 個のライブラリを一つずつコンパイルして、異常終了するファイルが無い。通るファイルの数を、変更の前後で記録する。

## テスト設計

試験は `languages/fsharp/tests/adr0324.rs` に置く。
期待する出力は、.NET 8.0.428 で作ったファイルに置く。

| 名前 | 内容 |
| --- | --- |
| `adr0324_i1_members_and_cases_stay_apart` | 表の `I1` の行 |
| `adr0324_i2_types_in_two_files` | 二つのファイル |
| `adr0324_i3_written_types_choose_by_count` | 注釈、別名、標準の型、`B.Box<int>` |
| `adr0324_i4_expressions_without_type_arguments` | 三つの決まりと誤り |
| `adr0324_i5_patterns_take_the_last_type` | 宣言の順を入れ替えた二つのプログラム |

`I6` は、今の試験で確かめる。
`A3` は、CI の一時の workflow で一度だけ計る。

## トレードオフ

### 型引数の数を、いつも付けるか

| 案 | 良い点 | 悪い点 |
| --- | --- | --- |
| いつも付ける（この案） | ファイルごとの下ろしが、ほかのファイルに依らない | 型引数を持つ型の記号が、全て変わる |
| 同じ名前の型があるときだけ付ける | 多くのプログラムの記号が変わらない | 全てのファイルの型を集めてから、記号を決める必要がある |

F# の記号を外から名前で呼ぶ使いかたは、型のメンバーには無い（推測）。
そのため、記号が変わることの害は小さいとみて、いつも付ける。

### 誤りにするだけの案

同じ名前の型を誤りにするだけなら、変更は小さい。
しかし、.NET のライブラリに倣った正しいプログラムが、名前を変えないと動かない。
そのため、誤りにするのは、この ADR を実装するまでの間だけにする。

## 参考文献

[^types]: F# Language Specification, "Name Resolution for Types" と "Named Types". [fsharp/fslang-spec](https://github.com/fsharp/fslang-spec) の `79b7053c`、`spec/inference-procedures.md` と `spec/types-and-type-constraints.md`
[^exprs]: F# Language Specification, "Name Resolution in Expressions". 同じ版の `spec/inference-procedures.md`
