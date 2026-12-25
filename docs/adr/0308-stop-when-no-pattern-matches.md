# ADR 0308: どの枝にも合わない照合で言語の例外を投げ、合わない例外は投げなおす

Status: accepted-pending {"depends":["docs/adr/0278-match-exceptions-in-ocaml.md","docs/adr/0279-write-ocaml-stderr-and-exit-codes.md"]}

## 文脈

OCaml、Koka、F#、Scala 3、Idris 2 のフロントエンドは、パターンの照合を同じ部品で下ろす。
この部品は、どの枝にも合わなかったとき、`0` を返す。
プログラムは、誤りを知らせずに `0` のまま続く。

同じ部品を、例外を捕まえる `try` の枝にも使う。
どの枝にも合わない例外は、外側へ伝わるべきだが、`0` という普通の結果に変わる。
失敗が消えるので、こちらのほうが気づきにくい。

OCaml の `try` と `match` の例外の枝は、[ADR 0278](0278-match-exceptions-in-ocaml.md) が投げなおすと決めた。
0278 は、ほかの言語と、どの枝にも合わない `match` を、決めていない。

[ADR 0170](0170-report-numeric-failures.md) は、IR が各言語の挙動に合わせられなければならないと定め、失敗が例外になる言語には `Throw` を割り当てた。
OCaml、F#、Scala 3、Koka では、合わない照合は、捕まえられる例外である。

この ADR は、四つの言語で、合わない照合の例外を投げる。
例外の土台が足りない Scala 3 では、土台が入るまで、捕まえられない失敗で止める。
Idris 2 では、元の言語と同じく、捕まえられない失敗で止める。
OCaml のほかの言語でも、合わない例外を投げなおす。

## 調査した事項

コードは mimoid の `1782f9b0` で読んだ。
動かした `mimoid-<言語>` は、2026-12-24 00:59 に入れた、それより古い版である。
ネイティブだけを動かした。
正しい結果は、OCaml 5.5.2、Koka 3.2.9、.NET SDK 8.0.428（`dotnet fsi`）、Scala 3.5.0、Idris 2 0.8.0 で確かめた。

| プログラム | 正しい結果 | mimoid |
| --- | --- | --- |
| OCaml の `try f () with Not_found -> 5`。`f` の中は `try raise Not_found with Failure _ -> 1` | `5` | `0` |
| F# の、`ArgumentException` だけを捕まえる `try` で `failwith "a"` を実行し、外側の `with _` が `5` を返す | `5` | `1` |
| Scala 3 の、同じ形のプログラム | `5` | `1` |
| 整数の `3` を、`1` の枝だけの照合に渡す（OCaml、F#、Scala 3、Idris 2） | 例外か失敗で終わる | `0` か `()` のまま、次の行へ進む |
| Koka の `Blue` を、`Red` と `Green` の枝だけの照合に渡す | 例外で終わる。関数の型に `exn` を書かなければ、型の検査の誤り | `0` を表示し、次の行へ進む |
| 文字列を返す照合で、どの枝にも合わない（OCaml、F#、Idris 2） | 例外か失敗で終わる | `139` で落ちる |

F# と Scala 3 の `1` には、別の原因がある。
例外の型を読まず、全ての例外に合う枝にしている。
[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) が、この二つの形をコンパイルの誤りにする。
Scala 3 の形は [ADR 0305](0305-infer-types-in-the-scala-frontend.md) が下ろす。
F# の形は、[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) の段 2 が下ろす。

### 元の処理系での、合わない照合の扱い

| 言語 | 合わないときに起きること | 全ての例外を受ける枝 |
| --- | --- | --- |
| OCaml | 例外 `Match_failure ("a.ml", 11, 8)` | `with _` が捕まえる |
| F# | 例外 `MatchFailureException` | `with _` が捕まえる |
| Scala 3 | 例外 `scala.MatchError` | `case e: Exception` が捕まえる |
| Koka | 例外 `a(3, 3): f: pattern match failure` | `try` が捕まえる |
| Idris 2 | `ERROR: Unhandled input for Main.g at B:4:1--4:8` を書いて止まる | 捕まえる枝が無い |

捕まえなかったときの終わりかたは、次のとおりだった。

| 言語 | 文面 | 書く先 | 終了コード |
| --- | --- | --- | --- |
| OCaml | `Fatal error: exception Match_failure("a.ml", 11, 8)` | 標準エラー出力 | `2` |
| F# | `Unhandled exception. Microsoft.FSharp.Core.MatchFailureException: The match cases were incomplete` と、呼び出しの跡 | 標準エラー出力 | `134` |
| Scala 3 | `Exception in thread "main" scala.MatchError: 3 (of class java.lang.Integer)` と、呼び出しの跡 | 標準エラー出力 | `1` |
| Koka | `uncaught exception: b(3, 3): f: pattern match failure` | 標準出力 | `0` |

どれも、照合を囲む `finally` の後始末は動いた。

OCaml の例外が持つ位置は、行と、`0` から数えた桁である。
`match` はその式の始め、`function` はその語、`let p = e in` は `let`、関数の引数はそのパターンの始めだった。
`match` を括弧で囲むと、括弧の始めになった。

F# の `for Some x in [Some 1; None] do …` は、合わない要素を飛ばし、例外を投げない。
リスト、配列、`seq` の中の `for` は、同じパターンで `MatchFailureException` を投げた。

Idris 2 で、`partial` を付けた関数 `g` の合わない結果を使わないときは、次のとおりだった。

| 式 | 結果 |
| --- | --- |
| `let _ = g 3`、`let x = g 3`（`x` を使わない） | 止まらずに進む |
| `const 1 (g 3)` | 止まらずに `1` になる |
| `%noinline` を付けた関数 `k` への `k (g 3)`（`k` は引数を使わない） | 止まる |
| `ignore (pure (g 3))` | 止まる |

### 原因

`compile_pat_arms`（`languages/common/src/ast_kit.rs:269-271`）は、枝が尽きると `int(0)` を返す。
呼ぶ所は 19 か所ある。

| 言語 | 呼ぶ関数（`languages/<言語>/src/lower.rs`） |
| --- | --- |
| OCaml | `lower_pat_let_chain`、`lower_match_cases`、`wrap_param_patterns` |
| Koka | `lower_matched_params`、`lower_stmt_list`、`lower_match_rules` |
| F# | `lower_type_defn`、`lower_let_vals`、`lower_lambda_with_pats`、`lower_ce_bang_bindings`、`lower_clauses` |
| Scala 3 | `lower_module_patdef`、`lower_block_patdef`、`lower_body`、`lower_catch_body`、`lower_match_cases` |
| Idris 2 | `lower_clause_list`、`lower_case_alts`、`lower_let_pat_cont` |

このうち例外の枝に使うのは、OCaml の `lower_match_cases`、F# の `lower_clauses`、Scala 3 の `lower_catch_body` と `lower_match_cases` である。
OCaml と F# の関数と、Scala 3 の `lower_match_cases` は、普通の照合にも使う。
この版は 0278 の実装を含まない。

Haskell はこの部品を使わない。
合わない照合は、GHC と同じく失敗で終わることを確かめた。

### 使える失敗

[ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) が、照合の失敗で止まる組み込み `__match_fail`（失敗の値 `7`）を足している。
ただし、引数の無い組み込みは、値を使わなければ消してよい計算として扱う（`crates/mimoid-ir/src/mcore/purity.rs:211`）。
五つの言語は正格なので、`ignore (g 3)` でも止まらなければならない。

[ADR 0259](0259-stop-on-unsupported-externals.md) は、`Throw` で包むことで、`__unsupported` を消えないようにした（`crates/mimoid-ir/src/frontend_ir.rs:1553-1560`）。
引数の計算が先に止まるので、例外は投げられない。

### 例外の土台

例外を投げて捕まえる `Throw` と `TryCatch` は、四つの言語のどれも使っている。
値の形と、捕まえなかったときの文面は、言語ごとに違う。

| 言語 | 今の例外の値 | 足りないもの |
| --- | --- | --- |
| OCaml | 構築子。`Match_failure` は、組み込みの例外の表にある（`languages/ocaml/src/externs.rs`） | 無い。文面は [ADR 0279](0279-write-ocaml-stderr-and-exit-codes.md) が書く |
| F# | `failwith` の文字列そのもの | 例外の型と `Message`。[ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md) が足す。`with _` で捕まえるだけなら、今の形で足りる |
| Koka | `std/core/exn` の `exception`。合わない照合のための `error-pattern` もある（`languages/koka/lib/std/core/exn.kk:27-29`） | 捕まえなかったときの文面 |
| Scala 3 | `Throwable` などのクラスのインスタンスと、文字列 | `MatchError`、型を見る `catch`、捕まえなかったときの文面。[ADR 0305](0305-infer-types-in-the-scala-frontend.md) の段 2 が後の二つを足す |

捕まえなかった例外は、`mimoid_entry` が文字列とみなして標準出力に書き、`1` で終わる（`languages/common/src/ir.rs` の `make_mimoid_entry`）。
Koka の例外は構築子なので、`throw("q")` で終わるプログラムは、壊れた文字を書いた。

## 実装すること

### 1. 枝が尽きたときの式を、呼ぶ側が渡す

`compile_pat_arms` に、枝が尽きたときの式を受け取る引数を足す。
既定の値は置かない。
呼ぶ側は、次のどちらかを必ず選ぶ。

| 所 | 渡す式 |
| --- | --- |
| 普通の照合、`let` と引数のパターン | 2 節の、言語ごとの式 |
| `try` の枝と、OCaml の `match` の例外の枝 | 捕まえた例外を、そのまま投げなおす式 |
| F# の文の `for p in e do` | `()`。合わない要素を飛ばす |

OCaml では、0278 の実装が足した「投げなおす腕」を、この引数に置き換える。
例外の枝を持つ `match` では、0278 が分けた値の列に 2 節の式を、例外の列に投げなおす式を渡す。
0279 の、`exit` の `Exit` を先に投げなおす腕は、そのまま残す。
F# の `lower_clauses` は、`match` と `try` の両方から呼ばれるので、尽きたときの式を引数で受け取る。
枝が一つも無いときの `int(0)` も、その式にする。

Scala 3 の `lower_catch_body` の終わりにある `int(0)` も、投げなおす式にする。
`e match` に枝が一つも無いときの `int(0)`（`languages/scala3/src/lower.rs` の `lower_infix_expr` と `lower_simple_expr`）は、普通の照合の式にする。

### 2. 合わない照合の式

| 言語 | 式 |
| --- | --- |
| OCaml | `Match_failure (ファイル, 行, 桁)` を投げる。値は、[ADR 0277](0277-assign-ocaml-mutable-fields.md) の 5 節の `Assert_failure` と同じ作りかたにする。位置は、調査のとおりにする |
| F# | `The match cases were incomplete` を、`failwith` と同じ形で投げる。0317 の段 2 が入れば、`MatchFailureException` のインスタンスにする |
| Koka | `error-pattern(場所, 定義の名前)` と同じ例外を投げる。場所は `b(3, 3)` のように、モジュールの名前と、照合の始めの行と桁にする |
| Scala 3 | 段 1 では、値 `7` で止まる式。段 2 では `scala.MatchError` を投げる |
| Idris 2 | 値 `7` で止まる式 |

値 `7` で止まる式は、`__match_fail` を `Throw` で包んだものである。
共通の関数 `match_fail()` を、`languages/common/src/ir.rs` に置く。

投げる式が使う標準ライブラリの型と関数は、プログラムがほかで使わなくても、必ず読み込む。

Scala 3 の `MatchError` は、`RuntimeException` を継ぐクラスとして、埋め込みの `Base.scala` に足す。
合わなかった値を持ち、`getMessage` は `<値の文字列> (of class <クラスの名前>)` を返す。
値の型が分からず、文面を作れないときは、`getMessage` を呼んだ所で、0305 の 6 節の文面を書いて値 `14` で止まる。
例外を投げることと捕まえることは、そのときも動く。

Idris 2 では、`let` で束縛した名前を本体が使わなければ、`IO` の束縛を除いて、その計算を作らない。
`let _ = g 3` は、最適化の有無によらず、元の処理系と同じく次へ進む。
`const 1 (g 3)` のように、関数に渡した後で使われない引数は、mimoid では計算するので止まる。
元の処理系が進むのは、`const` を展開して引数を消すからで、合わせるには同じ展開が要る。
この違いは残す。

### 3. 捕まえなかったとき

OCaml は、0279 の文面と終了コード `2` になる。
0279 は、`int` や `string` でない引数を `_` と書くので、組を一つ持つ `Match_failure` は `Match_failure(_)` になる。
`ocamlopt` は、`Match_failure`、`Assert_failure`、`Undefined_recursive_module` の三つだけは、組の中身を書く。
そこで、この三つでは、組の三つの値を `Match_failure("a.ml", 11, 8)` のように並べて書く。
Koka は、`mimoid_entry` の代わりに、`uncaught exception: <文面>` と改行を標準出力に書き、`1` で終わる入口を作る。
Koka の処理系の終了コードは `0` だが、失敗を呼び出し元に知らせるため `1` にする。
F# は、今の `failwith` と同じく文面を標準出力に書き、`1` で終わる。
0317 の段 2 が、標準エラー出力と `134` に直す。
Scala 3 は、段 2 で、0305 の 5 節の文面と `1` になる。

### 4. 段の分けかた

| 段 | 内容 | 待つもの |
| --- | --- | --- |
| 1 | F# と Scala 3 の投げなおし、OCaml、F#、Koka の例外、Scala 3 と Idris 2 の値 `7` | 0278、0279 |
| 2 | Scala 3 の `MatchError` | [ADR 0305](0305-infer-types-in-the-scala-frontend.md) の段 2 |

`finally` が動くことは、F# と Scala 3 では、[ADR 0307](0307-reject-unsupported-expressions-and-patterns.md) の `try … finally` が要る。

### 5. 前の ADR との関係

| ADR | 部分 | 関係 |
| --- | --- | --- |
| [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md) | `__match_fail` と失敗の値 `7` | 変えない。Idris 2 と、段 1 の Scala 3 でも使う |
| [ADR 0277](0277-assign-ocaml-mutable-fields.md) | 8 節の、一致する腕の無い `match` で `Match_failure` を投げること。別に決めるとしていた | 補う。この ADR で投げる |
| [ADR 0278](0278-match-exceptions-in-ocaml.md) | 5 節の、`compile_pat_arms` を変えないこと | 置き換える。OCaml の動きは変わらない |
| [ADR 0279](0279-write-ocaml-stderr-and-exit-codes.md) | 3 節の、引数の書きかた | 補う。位置の組を持つ三つの例外では、組の中身を書く |
| [ADR 0305](0305-infer-types-in-the-scala-frontend.md) | 5 節の、標準の例外の完全な名前 | 補う。`MatchError` だけは、`java.lang.` ではなく `scala.` で始める |

前の ADR の本文は変えない。
この ADR を採択するときに、ステータスの行へ関係を書く。

### 6. 文書

[仕様](../specifications.md)の各言語の節に、合わない照合の例外と、捕まえなかったときの終わりかたを書く。
失敗の表の値 `7` の行に、Idris 2 と、段 1 の Scala 3 も使うことを書く。

## 実装しないこと

- 呼び出しの跡を、捕まえなかったときの文面に付けること。
- Idris 2 の、合わない場所を書く文面。
- Idris 2 の、関数が使わない引数の計算を消すこと。
- 枝が足りないことを、コンパイルのときに知らせること。
- 枝が全てそろった照合から、届かない失敗の分岐を消すこと。大きさと速さは、実装の後に測って決める。

## 不変条件

- `I1`: どの枝にも合わない照合は、後の計算を実行せず、2 節の例外か失敗になる。
- `I2`: 照合の結果を使わなくても、`I1` が成り立つ。最適化の有無によらない。Idris 2 の、使わない `let` は除く。
- `I3`: `try` のどの枝にも合わない例外は、同じ値のまま外側へ伝わる。
- `I4`: どれかの枝に合う照合の結果は、この ADR の前と同じである。
- `I5`: 例外を投げる言語では、合わない照合を囲む `try` が捕まえ、`finally` の後始末が一度動く。
- `I6`: 捕まえなければ、文面を書き、`0` でない終了コードで終わる。

`g` は、`1` の枝だけを持つ関数である。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| OCaml の `g 3` を `with Match_failure (f, l, c)` で捕まえる | 照合のあるファイル、行、桁 | `I1`、`I5` |
| F# の `try g 3 with _ -> 77` | `77` | `I5` |
| Koka の `try` で捕まえた例外の `message` | `b(3, 3): f: pattern match failure` | `I5` |
| Scala 3 の `try g(3) catch { case _ => 77 }` | 段 1 は値 `7` で止まる。段 2 は `77` | `I1`、`I5` |
| Scala 3 の段 2 で、`case e: MatchError => e.getMessage` | `3 (of class java.lang.Integer)` | `I5` |
| Idris 2 の `printLn (g 3)` | 値 `7` で止まる | `I1` |
| Idris 2 の `let _ = g 3` の後の `putStrLn "after"` | `after` | `I2` |
| OCaml の `ignore (g 3); print_endline "after"` | `after` を書かずに終わる | `I2`、`I6` |
| 守りの条件が全て偽になる照合 | `g 3` と同じ | `I1` |
| F# の `try g 3 finally printfn "fin"`、OCaml の `Fun.protect` | `fin` を書いてから、例外が外へ出る | `I5` |
| 捕まえない `g 3`（OCaml、F#、Koka） | 3 節の文面と終了コード | `I6` |
| 内側の `try` が別の例外だけを捕まえ、外側が捕まえる。F# は、0307 が誤りにする `:?` を使わず、`with _ when 1 = 2 -> 1` のように条件が偽の枝で確かめる | 外側の結果になる | `I3` |
| F# の `for Some x in [Some 1; None; Some 3] do …` | 本体は `1`、`3` で動く | `I4` |
| 最後の枝が `_` の照合 | 今と同じ | `I4` |

## 受けいれ条件

- `A1`: 段ごとに、境界の表の行のテストが、ネイティブと wasm で通る。
- `A2`: 五つの言語の、今あるテストが通る。

## テスト設計

- `languages/<言語>/tests/adr0308.rs` に、境界の表の行ごとに一つのテストを書く。出力の全体と、終わりの値を比べる。
- OCaml の位置は、調査の五つの形の全てで、`ocamlopt` の出力と比べる。
- 結果を使わない照合が消えないことは、最適化ありと `--no-opt` の両方で確かめる。

## トレードオフ

五つの言語の全てを値 `7` で止める案は、小さく、早く入る。
しかし、照合の失敗を捕まえて続ける正しいプログラムが止まり、`finally` も動かない。
0170 の決定にも合わないので、土台の足りない Scala 3 にだけ、段 2 まで使う。

F# も、例外の型が入るまで止める案がある。
今の文字列の例外でも、`with _` と `finally` は元の言語と同じに動く。
型を見る枝と `e.Message` は、0317 まで誤りになるので、文字列であることは表に出ない。
そのため、待たずに投げる。

合わなかった結果を使わないプログラムと、`0` が偶然正しい値になるプログラムは、今は最後まで動き、この ADR の後は例外か失敗で終わる。

`__match_fail` の純粋さそのものを変える案は、Haskell の下ろしにも効く。
Haskell は、使わない失敗を消してよい言語なので、採らない。

## 参考文献

- [ADR 0163](0163-reject-unknown-builtins-and-abort-on-match-failure.md)
- [ADR 0170](0170-report-numeric-failures.md)
- [ADR 0259](0259-stop-on-unsupported-externals.md)
- [ADR 0277](0277-assign-ocaml-mutable-fields.md)
- [ADR 0278](0278-match-exceptions-in-ocaml.md)
- [ADR 0279](0279-write-ocaml-stderr-and-exit-codes.md)
- [ADR 0305](0305-infer-types-in-the-scala-frontend.md)
- [ADR 0307](0307-reject-unsupported-expressions-and-patterns.md)
- [ADR 0317](0317-lower-fsharp-ranges-use-and-type-tests.md)
