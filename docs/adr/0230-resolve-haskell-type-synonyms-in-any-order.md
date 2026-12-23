# ADR 0230: Haskell の型シノニムを、書いた順によらず解く

Status: accepted-pending

## 文脈

Haskell では、トップレベルの宣言を書く順に意味が無い。
型シノニムも、後で定義したシノニムを右辺に書ける。

```haskell
type A = Maybe B
type B = Int
```

mimoid の Haskell フロントエンドは、これを `unknown type 'B'` の誤りにする。
二つの行を入れ替えると受けいれる。

golem の `Golem.Emet.Embed` と `Golem.Doc.Drawing` は、この形を使う。
golem のソースを変えずにコンパイルするという目的のため、このままでは済まない。

この ADR は、型シノニムを、使われるものから先に展開する。
あわせて、循環した型シノニムの誤りの文面を決める。

## 調査した事項

調査は 2026-12-23 に、macOS の aarch64 で行った。
mimoid は main の `255095f` で、行番号もこの版のものである。
GHC は 9.10.3 で、`-XGHC2021` を付けた。

### 原因

`Infer::declare`（`languages/haskell/src/infer.rs:3406`）は、モジュールの型を次の順に登録する。

1. `data`、`newtype`、`class` の名前を登録する（3410-3432 行）。
2. 型シノニムを、書かれた順に、右辺を展開してから登録する（3433 行から）。
3. 構築子、パターンシノニム、クラス、関数の型、インスタンスを、この順に登録する。

2 の段で右辺に後のシノニムがあると、その名前はまだ登録されていない。
3433 行のコメントも `a synonym may use earlier ones` と書いている。

型シノニムの使用は、使う場所で右辺に置き換わる（`con_app`、866 行）。
このため、右辺を展開するときに、使うシノニムの右辺がそろっている必要がある。

### Haskell 2010 の決まりと GHC

Haskell 2010 の 4.2.2 節は、代数的データ型が間に入らない限り、型シノニムの再帰と相互再帰を許さない。
引数をそろえずに使うことも許さない。
次の表の「試作」は、後の「試作」の節のものである。

| 入力 | GHC | 今の mimoid | 試作 |
| --- | --- | --- | --- |
| `type A = Maybe B`、`type B = Int` | 受けいれる | `unknown type 'B'` | 受けいれる |
| 5 個のシノニムが、順に次のものを使う | 受けいれる | `unknown type 'B'` | 受けいれる |
| `type P a = Q a Int`、`type Q x y = Either y [x]` | 受けいれる | `unknown type 'Q'` | 受けいれる |
| `type P = Q`、`type Q = Maybe` | 受けいれる | `unknown type 'Q'` | 受けいれる |
| `type P = Q`、`type Q x = [x]`（引数が足りない） | 誤り（GHC-27346） | `unknown type 'Q'` | `type synonym 'Q' needs 1 arguments` |
| `type A = [A]` | 誤り（GHC-97522） | `unknown type 'A'` | `cycle in type synonyms: A` |
| `type A = Maybe B`、`type B = [A]`（どこでも使わない） | 誤り（GHC-97522） | `unknown type 'B'` | `cycle in type synonyms: A, B` |
| `type A = K Int A`、`type K x y = x`（展開すると `A` が消える） | 誤り（GHC-97522） | `unknown type 'A'` | `cycle in type synonyms: A` |
| `type A = [T]`、`data T = T A \| N`（`newtype` も同じ） | 受けいれる | 受けいれる | 受けいれる |
| `type A = Int`、`type A = Bool`（どこでも使わない） | 誤り（GHC-29916） | 受けいれる | `type 'A' is defined twice` |
| 取り込んだ `B`（右辺が `Int` でないもの）があり、`type A = B` の後に自分の `type B = Int` がある | 誤り（GHC-87543） | 取り込んだ `B` を使う | `ambiguous type 'B'` |
| `import qualified M`、`type A = B`、`type B = Maybe M.B` | 受けいれる | `unknown type 'B'` | 受けいれる |
| `module M (A)` の中の `type A = Maybe B`、`type B = Int` を、別のモジュールが使う | 受けいれる | `unknown type 'B'` | 受けいれる |

取り込んだ `B` がある行では、今の mimoid は GHC が誤りにするプログラムに、別の意味を与えている。
取り込んだ `B` も同じ右辺のシノニムのときは、mimoid は二つを同じものとみなすので（`infer.rs:403`）、今は受けいれ、この ADR の後も受けいれる見込みである（推測）。
GHC と同じ誤りにするには、定義したモジュールで見分ける必要があり、それは [ADR 0226](0226-export-haskell-names-written-with-a-qualifier.md) が決める。

### ほかの宣言の順

型シノニムのほかに、書いた順に頼る宣言は見つからなかった。
次の組はどれも、GHC と今の mimoid の両方が受けいれ、同じ結果を出力した。

- シノニムの右辺に書いた、後の `data` と `newtype`。
- 後のクラスとデータ型を使うインスタンス。後のクラスを上位に持つクラス。後のクラスを制約に書いたメソッド。
- 互いに参照するデータ型の、`Eq` と `Show` の導出。
- 後のパターンシノニムを使うパターンシノニム（型の宣言があるものと、無いもの）。
- 使った後に書いた優先順位の宣言。

構築子、クラスのメソッド、パターンシノニムの型、`where` の中の型に、後で定義したシノニムを書くことも、それ自体は通る。
そのシノニムが、さらに後のシノニムを使うときだけ誤りになり、試作で全て直った。

モジュールの順にも頼らない。
モジュールは取り込みの順に並べてから処理し、取り込みの循環は誤りにする（`languages/haskell/src/program.rs:941`、966）。

### golem と peg-hs

トップレベルの `type` の宣言を、正規表現で集めて数えた。
版は、golem が `506d9c2a2`、peg-hs が `3d6b7f2` である。

| リポジトリ | Haskell のファイル | 型シノニム | 後のシノニムを使う箇所 |
| --- | --- | --- | --- |
| golem | 1,131 | 150 | 2 ファイルの 5 箇所 |
| peg-hs | 256 | 31 | 0 |

5 箇所は次のとおりで、どれも製品のモジュールにある。

- `modules/golem-doc/src/Golem/Doc/Drawing.hs:28`: `ResolvedDrawing` が `ProcessColor`（30 行）を使う。
- `modules/golem-emet/src/Golem/Emet/Embed.hs:119`、131: `HostEffectCallback` と `HostModuleCallback` が `CChar`（150 行）を使う。
- 同じファイルの 143、150: `ParserCallback` と `CChar` が `Word8_`（152 行）を使う。

### 試作

`declare` の 2 の段を、下の「実装すること」のとおりに変えて試した。
変更は `infer.rs` だけである。
上の表の入力、`Golem.Emet.Embed`、MCOR の一致、既存の試験は、自分のモジュールの名前の扱いを足す前の試作で、並べ替えと `Golem.Doc.Drawing` は、足した後の試作で確かめた。

- 上の表の入力は、表の「試作」の列のとおりになった。受けいれた入力の出力は、GHC と同じである。
- `Golem.Emet.Embed` の型シノニムと `foreign` の宣言を、順を変えずに写したモジュールをコンパイルできた。これだけは、[ADR 0184](0184-call-c-functions-from-haskell.md) の実装のブランチ `1a52476` に同じ変更を当てて確かめた。
- `Golem.Doc.Drawing` は、`OverloadedStrings` のプラグマを足してコンパイルすると、`unknown type 'ProcessColor'` の誤りが消え、`no instance for 'Show (Int, Int, Int, Int)'` の誤りまで進んだ。この誤りは型シノニムと関係が無い。
- 3 個の鎖を並べ替えた 6 通りと、5 個の鎖を混ぜた順の一つで、出力が同じになった。
- 後のシノニムを使わない peg-runtime の 4 モジュール（`Position`、`Internal`、`Json`、`Syntax`）では、変更の前と後の MCOR が、619,108 バイトで一致した。
- 既存の試験のうち、`adr0121`、`adr0136`、`adr0137`、`adr0139`、`adr0166` の 26 件が通った。ほかの試験は動かしていない。

## 実装すること

### 展開の順

`declare` の 2 の段で、型シノニムを次の順に登録する。

1. シノニムごとに、右辺に現れる型の名前を集める。
2. 同じモジュールのシノニムを指す名前だけを残し、使う側から使われる側への辺とする。
3. グラフを強連結成分に分け、使われるものから先に、今と同じ展開と登録を行う。

成分に分ける処理には、関数の型推論が使う `sccs`（`infer.rs:2515`）を使う。
`sccs` は、使われる成分を先に返す。

2 では、修飾しない名前に加えて、自分のモジュールの名前で修飾した名前も、自分のシノニムを指すとみなす。
[ADR 0226](0226-export-haskell-names-written-with-a-qualifier.md) が、型の中の `Main.B` のような名前を引けるようにするからである。
0226 を実装するまでは、この形は今と同じく `unknown type` の誤りになる。
ただし `type A = [Main.A]` のような循環は、0226 を待たずに循環の誤りになる。

`type a :+: b = …` のように名前が演算子のシノニムも、同じに扱う。
型の演算子は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 9 節が読むので、0183 とこの ADR のうち、後に実装するほうが入れる。

`data`、`newtype`、`class` は辺にしない。
それらの名前は 1 の段で登録済みで、右辺の展開もそこで止まる。

型シノニムの引数の数は、今と同じく、使う場所で調べる。
先に展開した右辺を使うので、書いた順によらず同じ結果になる。

### 誤り

| 条件 | 誤り |
| --- | --- |
| 成分が二つ以上のシノニムを含むか、シノニムが自分を右辺に書く | `cycle in type synonyms: <名前>, <名前>` |
| 同じ名前の型シノニムを、一つのモジュールに二度定義する | `type '<名前>' is defined twice` |

循環の文面には、成分の全ての名前を、書いた順に示す。
循環が複数あれば、一つだけを示す。
どちらの誤りも、シノニムをどこかで使うかによらない。

二度の定義を誤りにするのは、名前ごとに一つの右辺を選ぶためである。
今は、使わなければ受けいれ、使うと `ambiguous type` の誤りになる。

### 仕様書

[仕様](../specifications.md)の Haskell の節に、型シノニムを書く順に意味が無いことと、循環を誤りにすることを書く。

## 実装しないこと

- 型シノニムとデータ型、データ型どうし、クラスどうしの、同じ名前の二度の定義の検査。今は、`type A = Int` と `data A = X` を並べて、どちらも使わなければ受けいれる。
- 上位クラスの循環を誤りにすること。今の mimoid は `class D a => C a` と `class C a => D a` の組を受けいれる。[ADR 0221](0221-support-the-rest-of-ghc2021.md) が誤りにすると決めている。
- `type A = forall a. Show a => a -> B` のような、右辺の `forall`。今の mimoid は、書いた順によらず、使うと誤りになる。
- 取り込んだ型と自分の型の名前が重なるときの引きかた。

## 型とデータ構造

`infer.rs` に、次の関数を足す。

```rust
/// The type synonyms of a module, each after the ones that it uses.
fn synonyms_in_order<'a>(
    module: &str,
    decls: &[&'a CstNode],
) -> R<Vec<(String, &'a CstNode)>>
```

`TypeEntity`、`HaskellInterface`、中間表現は変えない。

## CLI の呼び出しとヘルプ

変えない。

## 不変条件

- I1: 受けいれるモジュールの型シノニムの宣言を並べ替えても、コンパイルの成否とプログラムの出力は変わらない。
- I2: 型シノニムの循環を含むモジュールは、シノニムを使うかによらず、循環の全ての名前を書いた順に示す誤りになる。
- I3: 循環する経路の全てに `data` か `newtype` が入る型は、循環の誤りにならない。
- I4: 後のシノニムを使わず、同じ名前のシノニムを二度定義しないモジュールでは、出力の MCOR が、この変更の前とバイト単位で等しい。
- I5: 一つのモジュールに同じ名前の型シノニムが二つあれば、使うかによらず誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 型シノニムが無い | 今と同じ | I4 |
| 型シノニムが一つで、`Int` だけを使う | 今と同じ | I4 |
| 5 個のシノニムの鎖を、逆順と、混ぜた順に書く | 同じ出力 | I1 |
| 引数を持つ後のシノニムを、引数をそろえて使う | 受けいれる | I1 |
| 引数を持つ後のシノニムを、引数をそろえずに使う | 前に書いたときと同じ誤り | I1 |
| 公開したシノニムが、公開しない後のシノニムを使い、別のモジュールが取り込む | 受けいれる | I1 |
| クラスのメソッド、構築子、パターンシノニムの型、`where` の中の型が、後のシノニムを使うシノニムを使う | 受けいれる | I1 |
| `type A = [A]` | `cycle in type synonyms: A` | I2 |
| 三つのシノニムの循環で、書いた順が `B`、`A`、`C` | `cycle in type synonyms: B, A, C` | I2 |
| 循環と、それを使う循環の外のシノニム | 循環の中の名前だけを示す | I2 |
| `type A = K Int A`、`type K x y = x` | `cycle in type synonyms: A` | I2 |
| `type A = [T]`、`data T = T A` | 受けいれる | I3 |
| `import qualified M`、`type B = M.B` | 受けいれる | I3 |
| `type A = Int`、`type A = Bool` | `type 'A' is defined twice` | I5 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、期待のとおりになる。
- A2: 表のうち GHC 9.10.3 が受けいれる入力の出力が、GHC と一致する。
- A3: 既存の試験が通る。

## テスト設計

`languages/haskell/tests/adr0230.rs` に、次の試験を置く。

- `adr0230_i1_order_of_synonyms_has_no_meaning`: 3 個の鎖の全ての並べ替え（6 通り）と、5 個の鎖の逆順と混ぜた順を動かして、出力を比べる。表の I1 のほかの入力も確かめる。
- `adr0230_i2_cycles_are_errors`
- `adr0230_i3_data_types_break_cycles`
- `adr0230_i4_output_is_unchanged`: 後のシノニムを使わない入力の MCOR の指紋を、変更の前の版で取った値と比べる。
- `adr0230_i5_duplicate_synonyms_are_errors`

## トレードオフ

### 使うときに展開する案

名前と右辺の構文木を先に登録し、使うときに展開する方法もある。
並べ替えは要らないが、循環を展開の途中で見つけることになり、使わないシノニムの循環を見逃す。
同じ右辺を何度も変換することにもなる。

### 登録できるまで繰り返す案

登録に失敗したシノニムを後に回し、進まなくなるまで繰り返す方法もある。
存在しない型の名前と循環を区別できない。
取り込んだ型と同じ名前のシノニムが後にあると、今と同じく、取り込んだ型を使ってしまう。

### 循環を GHC と同じ文面で示す案

GHC は、循環する宣言の本文と行を全て示す。
mimoid の型の誤りの多くは行を持たないので、名前だけを示す。
行を示すことは、型の誤り全体の変更として別に決めるべきである。

## 参考文献

- [Haskell 2010 Language Report: 4.2.2 Type Synonym Declarations](https://www.haskell.org/onlinereport/haskell2010/haskellch4.html#x10-730004.2.2)
