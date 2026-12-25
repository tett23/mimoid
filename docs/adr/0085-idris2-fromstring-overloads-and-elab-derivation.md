# ADR 0085: Idris 2 の FromString 多相、%runElab による導出、および標準の基本型とインターフェースを下ろす

Status: superseded [{"part":"実装しないことのうち、`FromInteger` の辞書の呼び出し","by":["docs/adr/0312-follow-each-languages-numbers-and-bounds.md"],"kind":"replace"}]

## 文脈

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の型検査は、整数リテラルを多相のメタ変数として扱う一方で、文字列リテラル（`StrLit`）を無条件に `String` 型とみなしている。
しかし Idris 2 では、`Prelude`（`Builtin.idr`）の `FromString` インターフェースにより、期待型が `Name`（`Language/Reflection/Syntax.idr`）や `Doc`（`Text/PrettyPrint/Bernardy/Interface.idr`）の位置にある文字列リテラルが `fromString` の呼び出しとして扱われる。
そのため、`idris2-dom` を含む複数のライブラリが `Derive/Abs.idr:15:56: type mismatch: expected Name, found String` で停止する。

また、選んだ 10 個のライブラリのコード群には、267 件の `%runElab` 宣言（`RunElabDecl`）が存在する。
これらは主に `Eq`、`Ord`、`Show`、`Generic`、`Meta`、`Hashable`、`Pretty` などのインターフェース実装をデータ型やレコード型から自動導出する。
[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) は `RunElabDecl` を下ろせない宣言としてエラーにするため、`idris2-sop` の `Generics/Derive.idr:254:1` や `idris2-json` 依存の `Data/Enum.idr:22` がこの宣言で停止する。

さらに、`FromString Name` の定義（`Language/Reflection/Syntax.idr:23`）や `%runElab derive "Nat" [Generic, Meta]`（`Generics/Derive.idr:254`）のように、ユーザーコードが `Prelude` や `base` の標準インターフェースと標準データ型に対して実装や導出を行うが、現行の `mimoid-idris2` にはこれらの定義が組み込まれていない。
この ADR は、`Prelude` の基本型と基本インターフェースを型テーブルへ登録し、文字列リテラルの `FromString` 多相と、標準的な `%runElab` 導出宣言（および `%transform` の読み飛ばし）を下ろす仕様を定める。

## 調査した事項

ユニーク 947 個の `.idr` ファイルと、手元の `Idris2-3c872b8` リポジトリの標準ライブラリを調べた。

`Builtin.idr`（216-235 行）は `%stringLit fromString` プラグマと `interface FromString ty where fromString : String -> ty`、および `FromString String` の実装を定義している。
947 ファイル内では、`Language/Reflection/Syntax.idr:23` が `FromString Name` を、`Text/PrettyPrint/Prettyprinter/Doc.idr:366` 等が `FromString Doc` を実装している。
`Derive/Abs.idr:15`（`allImplicits p "Abs"`）や `Bernardy/Interface.idr:156` では、期待型 `Name` や `Doc opts` の位置に文字列リテラルが渡されている。

947 ファイルにある 267 件の `%runElab` 行を先頭の関数名で分類すると、次の 5 種類のみであった。

| 呼び出し形 | 件数 | 主な導出対象 |
| --- | ---: | --- |
| `derive` | 254 のうち大部分 | `Show` (115), `Eq` (105), `PrettyVal` (50), `Pretty` (44), `Generic` (43), `Meta` (43), `Ord` (33), `Hashable` (19), `FromString` (3), `Semigroup` (3), `Monoid` (3), `DecEq` (2) |
| `deriveIndexed` | 1 以上 | `Show`, `Eq`, `Ord`, `Hashable` |
| `deriveMutual` | 1 以上 | `Hashable` |
| `derivePattern` | 1 | `Show`, `Eq`, `Ord` |
| `deriveParserState` | 2 | パーサ状態生成（専用マクロ） |

また、`Generics/Derive.idr:254-279` では、`Nat`、`Maybe`、`Either`、`List`、`List1`、`Dec`、`Ordering`、`Bool`、`Prec` など標準データ型への `%runElab derive "..." [Generic, Meta]` が並んでいる。
`TransformDecl`（`%transform`）は 947 ファイル中 4 ファイルにあり、いずれも実行時の意味を変えない最適化の書き換え指示である。

## 実装すること

### 標準の基本型と基本インターフェースの登録

`Tables` の構築時（`build_tables`）に、入力ソースが自ら同名の型やインターフェースを宣言していない限り、Idris 2 `Prelude` の基本型と基本インターフェースを既定のテーブルへ登録する。

- 基本データ型：`Nat`（構築子 `Z`, `S`）、`Bool`（`False`, `True`）、`Ordering`（`LT`, `EQ`, `GT`）、`Maybe`（`Nothing`, `Just`）、`Either`（`Left`, `Right`）、`List`（`Nil`, `::`）、`List1`（`:::`）、`Pair`（`MkPair`）、`Unit`（`MkUnit`）、`Dec`（`Yes`, `No`）、`Prec`（`Open`, `Equal`, `App`, `PrefixMinus`, `User`）。
- 基本インターフェースとメソッド型：`FromString`（`fromString : String -> ty`）、`Eq`（`(==) : ty -> ty -> Bool`, `(/=) : ty -> ty -> Bool`）、`Ord`（親 `Eq ty` と `compare`, `(<)`, `(>)`, `(<=)`, `(>=)`, `max`, `min`）、`Show`（`show : ty -> String`, `showPrec : Prec -> ty -> String`）、`Semigroup`（`(<+>) : ty -> ty -> ty`）、`Monoid`（親 `Semigroup ty` と `neutral : ty`）、`Functor`（`map`）、`Applicative`（`pure`, `(<*>)`）、`Monad`（`(>>=)`, `join`）。
- 既定の実装：`FromString String`、`Eq`/`Ord`/`Show` のプリミティブ型（`Int`, `Integer`, `Double`, `String`, `Char`, `Bool`, `Bits8`, `Bits16`, `Bits32`, `Bits64`, `Nat`, `Ordering`）とコンテナ（`List a`, `Maybe a`）の実装。

入力モジュールに同名の型やインターフェースが宣言されている場合は、入力側の定義が優先される。
`Eq`, `Ord`, `Show` の組み込み実装が参照された場合、プログラム内にユーザー定義 `ImplDecl` がある型については [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の辞書解決を使い、プリミティブ既定実装は組み込み演算（等値比較、`show`、文字比較など）へ下ろす。

### 文字列リテラルの `FromString` 多相

型検査（`languages/idris2/src/lower/check.rs`）において、式位置の `StrLit` は無条件に `String` 型を返すのではなく、新鮮なメタ変数（`str_lit_metas` に記録）を返す。
`tc_finish` において未解決の `str_lit_metas` は `String` に単一化する。

`StrLit` の型が `String` 以外の型 `T`（または `FromString T` が解決可能な具体的な型）に決まった場合、型検査器は `FromString T` の制約を解決して `Decision::Method { iface: "FromString", index: 0, dict }`（あるいは `Decision::Dicts` 相当）をその `StrLit` 節点のオフセットへ記録する。
下ろし（`languages/idris2/src/lower.rs`）は、その `StrLit` に `FromString` の決定があるとき、`FrontendExpr::StrLit` に対して決定された辞書の `fromString` メソッドを呼び出す式へ変換する。
`FromString String`（または決定が無い場合）は、従来どおりそのまま `FrontendExpr::StrLit` として下ろす。

### `%runElab` による標準的な導出宣言の合成

最上位の `RunElabDecl` が `derive`、`deriveIndexed`、`deriveMutual`、`derivePattern` の呼び出し形であり、対象型名（文字列リテラルまたは `Name` のリスト）と導出対象リスト `[...]` を読み取れる場合は、エラーにせず次の処理を行う。

- 導出対象のうち、既知の標準インターフェース（`Eq`, `Ord`, `Show`, `FromString`, `Semigroup`, `Monoid`, `Generic`, `Meta`, `Hashable`, `Pretty`, `PrettyVal`, `DecEq`, `FromInteger`, `DoubleLit`）の実装を合成対象とする。
- 各 `(対象型, インターフェース)` ごとに、型パラメータを制約（`Eq a => Eq (T a)` 等）として持つ `Instance` を `Tables::instances` へ登録し、実行時の辞書構築関数（`Eq`、`Ord`、`Show` は構築子タグやフィールド比較と表示の関数、その他は型名に応じた辞書コンストラクタ）を自動生成する。
- `Show` 導出の既定の書式は、引数が無い構築子を `"Con"`、引数を持つ構築子を `"Con " ++ show arg`（引数が複数の場合は空白区切り）とする。
- 対応するデータ型またはレコード型がテーブルに存在しない場合や、`deriveParserState` など汎用リフレクション評価を要する `RunElabDecl`、および式位置の `%runElab` は、これまで通り `unsupported declaration RunElabDecl`（または未対応エラー）として報告する。

### `TransformDecl`（`%transform`）

`%transform` はコンパイラ最適化のための書き換えヒントであるため、`check_top_decl` および各宣言走査でコードを出さない宣言（`Ok(())`）として扱う。

## 実装しないこと

- 任意の Idris 2 コードをコンパイル時評価する汎用 `Elab` モナドインタプリタ（`deriveParserState` および式中の `%runElab`）。
- `FromInteger`、`FromDouble`、`FromChar` に対するユーザー定義辞書の呼び出し生成。
- `base`、`contrib`、`linear` の全モジュールのソースファイル埋め込み。

## 型とデータ構造

`Tc`（`languages/idris2/src/lower/check.rs`）に `str_lit_metas: Vec<(usize, (usize, usize), u32)>` を追加し、`tc_finish` で解決後に `Decision::Method` を記録する。

```rust
// check.rs の Tc
str_lit_metas: Vec<(usize, (usize, usize), u32)>, // (key, (line, col), meta_id)
```

また、組み込み型と組み込みインターフェースは `languages/idris2/src/lower/tables.rs` の `register_builtins(&mut Tables)` で構築し、実ソースから読んだ宣言で上書きできるようにする。

## 不変条件

- `I1`: ユーザー定義の `FromString T` 実装があるとき、型 `T` が期待される位置の文字列リテラル `"abc"` は `fromString "abc"` の実装を呼び出す。
- `I2`: 期待型が決まらない文字列リテラルは `String` として扱われ、従来の文字列出力が変わらない。
- `I3`: `Nat`、`Ordering`、`Maybe`、`Either`、`List` などの標準データ型と `Eq`、`Ord`、`Show`、`FromString` などの標準インターフェースをプログラム内の実装や制約で宣言なしに利用できる。
- `I4`: `%runElab derive "T" [Eq, Ord, Show]`（および `deriveIndexed`, `deriveMutual`, `derivePattern`）で導出した型 `T` に対して `==`, `compare`, `show` および `Generic`/`Meta`/`Hashable`/`Pretty` の制約解決が通る。
- `I5`: 対応外の `%runElab`（例：`%runElab customMacro`）は引き続き `unsupported declaration RunElabDecl` のエラーになる。
- `I6`: `%transform`（`TransformDecl`）を含むファイルがエラーにならずコンパイルできる。
- `I7`: 既存のテストはプログラムを変えずにすべて通り、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち `%transform` と標準インターフェースの `implementation` を下ろせない宣言の例にしているものは、依然として下ろせない形式へ差し替える。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `data Tag = MkTag String` と `FromString Tag where fromString s = MkTag s`、`the Tag "ok"` | `MkTag "ok"` | `I1` |
| `putStrLn "hello"`（期待型 `String`、または型注釈なし `let s = "hello"`） | `"hello"` | `I2` |
| `FromString` 実装の無い型 `data NoStr = MkN` に `the NoStr "x"` | `no implementation of FromString for NoStr` | `I1` |
| `Eq`, `Show` の宣言を書かずに `data Color = R \| G` と `Eq Color` の実装を定義 | `Eq` が解決する | `I3` |
| `data Box a = MkBox a` に `%runElab derive "Box" [Eq, Show]`、`(MkBox 1 == MkBox 1)` と `show (MkBox 42)` | `True` と `"MkBox 42"` | `I4` |
| `%runElab derive "Nat" [Generic, Meta]` と `Generic Nat` を要求する制約関数 | 制約が解決する | `I3`, `I4` |
| `%runElab unknownElabAction` | `unsupported declaration RunElabDecl` | `I5` |
| `%transform "t" f x = x` を含むモジュール | 正常終了 | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行の自動テストを `languages/idris2/tests/adr0085.rs` に書き、ネイティブと Wasm の両方で通る。
- `A2`: 既存の `languages/idris2` のテストと `cargo clippy --all-targets -- -D warnings` がすべて通る。
- `A3`: 10 個の Idris 2 ライブラリを再実行し、すべてのファイルで `TransformDecl` エラーと `derive` 系 `RunElabDecl` エラーと `FromString` による型不一致が無くなったことを確かめる。

## テスト設計

`languages/idris2/tests/adr0085.rs` に、不変条件の境界表の各行に対応するテストを `adr0085_i1_...` の名前で先に書き、失敗することを確かめてから実装する。
出力を確かめる行は `assert_e2e_wasm_and_native` を用いてネイティブと Wasm の両方で動かす。
`languages/idris2/tests/e2e.rs` の `adr0051_i1_transform_is_reported` と `adr0051_i1_implementation_is_reported` は、本 ADR により `%transform` と標準 `Show` 実装が受け付けられるため、下ろせないまま残る宣言の例（`%runElab foo` や `using` 付きの `ImplDecl`）へ差し替える。

## トレードオフ

標準の基本型やインターフェースを Rust コード内のテーブル定義として組み込む方法は、Idris 2 の `Prelude` ソース全体を埋め込んで毎回構文解析する方式（[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) や [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)）に比べ、コンパイル速度が劣化せず依存型を使った `Prelude` 本体の未実装機能に引きずられない。
一方で、`Prelude` の全関数本体までは提供しないため、標準ライブラリの個別関数の不足は必要に応じて後の ADR でソース埋め込みまたは組み込み追加として補う必要がある。

`%runElab` を汎用インタプリタではなく主要な導出パターンの合成として実装する選択は、調査で確認した 267 件のほぼすべて（`derive*` 系）を即座に処理できる。
代わりに、`deriveParserState` などライブラリ固有の任意のリフレクションマクロはエラーに留まる。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- idris-lang/Idris2 (`3c872b8`) の `libs/prelude/Builtin.idr` 216-235 行
- 調べた版: tett23/mimoid `ed06255` の `languages/idris2/`、および 947 個のユニーク `.idr` ファイルの集計
