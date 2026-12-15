# ADR 0062: Idris 2 の `parameters` と `using` の塊と、決定の引数を持つ `interface` を下ろす

Status: accepted-pending

## 文脈

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) は、Idris 2 のフロントエンドに型の検査を足し、`record` と `interface` を型で下ろした。
ただし、`parameters` と `using` の塊（`ParamDecls`、`UsingDecls`）は、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言のまま残した。
その実装は、決定の引数（`| a`）を持つ `interface` も下ろせない宣言にした（`languages/idris2/src/lower/tables.rs` 375-377 行の `unsupported_iface`）。

[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) を入れたコンパイラで選んだライブラリを検査すると、Idris 2 の 10 個のうち 8 個は下ろせない宣言で止まる。
そのうち 5 個は `parameters` の塊で、2 個は決定の引数を持つ `interface`（Idris 2 の `contrib` の `Control/Category.idr` 6 行）で止まる。

この ADR は、`parameters` と `using` の塊を、中の定義に引数と制約を足した定義として下ろし、決定の引数を持つ `interface` を、決定の引数だけで実装を選ぶ形で下ろす。

## 調査した事項

2026-12-15 に、`mimoid` の main（`0c3473e`）のコンパイラで、選んだライブラリを同じ言語の依存と一緒にコンパイルした。
Idris 2 の最初のエラーは次のとおりである。

| 最初のエラー | ライブラリ |
| --- | --- |
| ``unsupported declaration `ParamDecls` `` | idris2-async、idris2-dom-mvc、idris2-dom、idris2-json、idris2-sop |
| ``unsupported declaration `IfaceDecl` ``（決定の引数） | TensorType、idris2-tls |
| ``unsupported declaration `RecordDecl` `` | idris2-elab-util |
| 構文エラー | deptycheck、idris2-hedgehog |

検査に使う 947 個の Idris 2 のファイルのうち、行頭（字下げを含む）に `parameters` を持つものは 80 個、`using` を持つものは 1 個、`interface` の宣言の行に `|` を持つものは 32 個である（grep による数）。

文法（`languages/idris2/grammar/Idris2.hpeg` 395-412 行）は、`parameters` の塊を `ParamBody` として、型を付けた引数の並びか、括弧の中の `名前 : 型` の並びと、字下げのブロックとして読む。
`using` の塊は `UsingBody` として、括弧の中の制約か `名前 : 型` の並びと、ブロックとして読む。
決定の引数は、`IfaceBody`（同じ文法の 326-328 行）が `|` の後の名前の並びとして読む。

Idris 2 の意味は、idris-lang/Idris2（`cecc1d5d9d`）で次のとおりである。
`parameters` の塊の中の定義の名前は、塊の中では塊の引数を適用した項に展開される（`src/TTImp/ProcessParams.idr` 50-56 行）。
`using` の塊は、中の型の宣言に現れる名前にだけ束縛を足す（`src/TTImp/BindImplicits.idr` 130-162 行の `getUsing` と `addUsing`）。
`名前 : 型` は多重度 0 の暗黙の引数になり、制約は、その型の変数が宣言の型に現れるときに `auto` の引数になる。
`interface` の制約の解決は、当てはまる実装が二つ以上あれば、使う箇所で `Multiple solutions found` のエラーにし（`src/Core/AutoSearch.idr` 420-427 行の `searchNames` と `exactlyOne`）、実装の宣言どうしの重なりは検査しない。

## 実装すること

### `parameters`

`parameters (x : A) (0 t : Type) ...` の塊の中の各定義は、塊の引数を、宣言の型の先頭に明示の引数として足した定義として下ろす。
塊の中で、塊の中の定義を呼ぶ式は、塊の引数を同じ順に先頭に渡す呼び出しとして下ろす。
塊の外から呼ぶ式は、Idris 2 と同じく、塊の明示の引数を明示して渡す。
`{a : Type}` のような暗黙の引数は、宣言の型の暗黙の引数として足す。
`{auto _ : Show a}` のような、`interface` の制約を型に持つ `auto` の引数は、宣言の型の制約として足す。
塊の引数のうち、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) で消す引数（型の引数と、多重度 0 の引数）は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の決まりのとおり消す。
入れ子の `parameters` の塊は、外の塊の引数の後に内の塊の引数を足す。

### `using`

`using (Show a, x : T)` の塊の中の各定義は、Idris 2 と同じく、宣言の型に現れる名前にだけ束縛を足した定義として下ろす。
`名前 : 型` は、その名前が宣言の型に現れるとき、多重度 0 の暗黙の引数として足す。
制約は、その型の変数が宣言の型に現れるとき、宣言の型の制約として足す。

### 決定の引数を持つ `interface`

`interface C a b | a where ...` の決定の引数（`|` の後の名前）を持つ `interface` は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) と同じく辞書の型として下ろす。
制約の解決は、決定の引数の位置の型だけで実装を選び、ほかの引数の型は、選んだ実装の頭から単一化で決める。
決定の引数の位置の型が決まらない制約は、[ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md) の `cannot determine the type for` のエラーにする。
決定の引数の位置の型に当てはまる実装が二つ以上ある制約は、Idris 2 と同じく、実装の宣言ではなく使う箇所で、`` <行>:<列>: ambiguous implementation of `<interface>` for `<型>` `` のエラーにする。

## 実装しないこと

- `parameters` の塊の中の `%runElab` などの、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言のまま残る宣言。
- `record` の暗黙のフィールドなど、idris2-elab-util が止まる `RecordDecl` の形。調べた上で、別の ADR にする。
- 構文エラー（[ADR 0060](0060-grammar-gaps-found-by-the-library-trial.md) の草案の範囲）。

## 不変条件

- `I1`: `parameters` の塊の中の定義は、塊の引数を先頭に持つ関数として、塊の外から呼べる。
- `I2`: 塊の中の定義どうしの呼び出しは、塊の引数を暗黙に受け渡す。入れ子の塊の定義は、外の塊の引数を内の塊の引数より前に持つ。
- `I3`: 消す引数（型の引数と多重度 0 の引数）は、下ろした関数の引数に含まれない。
- `I4`: `using` の塊の制約と `名前 : 型` は、宣言の型に現れるとき、中の定義の制約と暗黙の引数になる。
- `I5`: 決定の引数を持つ `interface` の制約は、決定の引数の型だけで実装を選び、ほかの引数の型をその実装から決める。
- `I6`: 決定の引数の型に当てはまる実装が二つ以上ある制約は、使う箇所で `ambiguous implementation` のエラーになる。使わなければエラーにならない。
- `I7`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。ただし、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストのうち `parameters`、`using`、決定の引数を持つ `interface` を下ろせない宣言の例にしたものは、受けいれ条件 `A2` のとおり入力を替える。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `parameters (n : Int)` の中の `add : Int -> Int` と `add x = x + n`、外から `add 1 41` | `42` | `I1` |
| 同じ塊の中の `twice : Int -> Int` と `twice x = add (add x)`、外から `twice 1 40` | `42` | `I2` |
| 外の `parameters (a : Int)` と内の `parameters (b : Int)` の中の `d : Int` と `d = a - b`、外から `d 50 8` | `42` | `I2` |
| `parameters (0 t : Type) (n : Int)` の中の `konst : t -> Int` と `konst _ = n`、外から `konst String 42 "x"` | `42`、下ろした `konst` の引数は 2 個（`n` と明示の引数） | `I1`, `I3` |
| `using (Show a)` の中の `sh : a -> String` と `sh = show`、`sh (the Int 1)` | `"1"` | `I4` |
| `using (a : Type)` の中の `ident : a -> a` と `ident x = x`、`ident (the Int 5)` | `5`、下ろした `ident` の引数は 1 個 | `I3`, `I4` |
| `interface Conv a b \| a where conv : a -> b` と、`conv = show` の `Conv Int String` の実装、`conv (the Int 1) ++ "!"` | `"1!"`（結果の型は実装から決まる） | `I5` |
| `Conv Int String` と `Conv Int Bool` の二つの実装と、`conv (the Int 1)` を使う式 | `ambiguous implementation` | `I6` |
| `Conv Int String` と `Conv Int Bool` の二つの実装だけで、`conv` を使わない | エラーにならない | `I6` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) のテストで `parameters`、`using`、決定の引数を持つ `interface` を下ろせない宣言の例にしたもの（`languages/idris2/tests/e2e.rs` の `adr0051_` で始まるテストのうち `ParamDecls`、`UsingDecls`、`IfaceDecl` を期待するもの）は、下ろせない宣言のまま残る別の形に入力を替える。
- `A3`: 選んだライブラリの検査を回し直し、`ParamDecls` と決定の引数の `IfaceDecl` が最初のエラーになるファイルが無くなったかを、`docs/research/` の新しい文書に記録する。

## テスト設計

`languages/idris2/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0062_i2_calls_inside_a_parameters_block_pass_the_parameters` のように、ADR の番号と不変条件の番号で始める。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

`parameters` の塊を、引数を足した最上位の定義に書き換える作りは、Idris 2 の意味（塊の明示の引数は、塊の外からは明示の引数として見える）と一致する。
代わりに、塊の中の呼び出しに引数を足す書き換えが要り、塊の中で同じ名前を局所に束縛し直す式では、書き換えを誤る危険がある。
局所の束縛は、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の解決の順で塊の定義より先に見つかるので、書き換えの対象にしない。

決定の引数だけで実装を選ぶ作りは、Idris 2 の決定の引数の意味に従う。
決定の引数を無視してすべての引数で選ぶと、`printLn (conv (the Int 1))` のように結果の型を文脈が決めない式で、実装を選べない。
重なる実装を使う箇所でだけエラーにする作りも Idris 2 に従うので、Idris 2 で通るライブラリを、使わない実装の重なりで止めない。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0057](0057-type-checking-for-idris2-records-and-interfaces.md)
- Idris 2 documentation, "Interfaces" の "Determining Parameters"。https://idris2.readthedocs.io/en/latest/tutorial/interfaces.html
- 調べた版: tett23/mimoid `0c3473e` の `languages/idris2/grammar/Idris2.hpeg` 326-328 行と 395-412 行、`languages/idris2/src/lower/tables.rs` 375-377 行
- 調べた版: idris-lang/Idris2 `cecc1d5d9d` の `src/TTImp/ProcessParams.idr`、`src/TTImp/BindImplicits.idr`、`src/Core/AutoSearch.idr`
