# ADR 0278: OCaml の `match … with exception …` を動かし、合わない例外を投げ直す

Status: superseded [{"part":"`compile_pat_arms` を変えないこと（5 節）","by":["docs/adr/0308-stop-when-no-pattern-matches.md"],"kind":"replace"}]

## 文脈

OCaml では、`match` の腕に `exception Not_found -> …` を書くと、調べる式が投げた例外を受け取れる。
`mimoid-ocaml` は、この腕を「何にでも一致する腕」と読む。
そのため、例外は受け取られず、例外が起きないときに、この腕が選ばれることもある。

`try … with` にも、近い所に不具合がある。
どの腕にも合わない例外は、外の `try` に届かなければならない。
今は、`try` の値が整数の `0` になる。
文字列を期待した続きの処理は、`0` をアドレスとして読み、異常終了する。

この二つは、同じ処理で直る。
OCaml の手引きは、`match` の例外の腕に合わない例外を、`try` と同じに投げ直すと定めている。[^patterns]
この ADR は、二つをまとめて直す。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
mimoid は main の `aec5f0a2` に、浮動小数点数のビットの演算を足した `94357e4d` で、行番号もこの版のものである。
OCaml の動きは、OCaml 5.5 の手引きを根拠にする。
期待する出力は、ocaml/ocaml の `fa9d1970`（5.7.0+dev0）を手元でビルドした `ocamlopt` で確かめた。

### OCaml の決まり

手引きの「Exception patterns」の節は、次のように定める。[^patterns]

- `exception p` は、`match … with` の腕のいちばん外か、いちばん外の `|` の中にだけ書ける。ほかの場所は、型検査が拒む。
- 例外の腕は、調べる式の評価が例外を投げたときに使う。投げた例外を、例外の腕と順に合わせる。
- どの腕にも合わなければ、`try … with` と同じに、例外を投げ直す。
- 腕の本体は、値の腕も例外の腕も、例外を受け取る範囲の外にある。したがって、本体は末尾の位置にある。
- 全ての腕が例外の腕なら、誤りである。

この文書では、`exception p` の腕を例外の腕、ほかの腕を値の腕と呼ぶ。

### 今の下ろしかた

文法は、`PatGen <- K<'exception'> ExtAttrs PatGen` として読む（`languages/ocaml/grammar/OCaml.hpeg:570`）。
`lower_pat_gen` は、この形を知らず、「何にでも一致する」を返す（`languages/ocaml/src/lower.rs:5202`）。

腕は、`compile_pat_arms` が、上から順に調べる式に変える。
腕が尽きると、整数の `0` を返す（`languages/common/src/ast_kit.rs:239-241`）。
`try` の腕も、同じ関数を通る（`lower.rs:3979`）。

### 今の動き

ネイティブの実行形式の結果である。

| プログラム | 正しい出力 | 今の出力 |
| --- | --- | --- |
| `match failwith "x" with n -> n \| exception _ -> 9` | `9` | 例外が外へ出て終わる |
| `match 1 with exception Not_found -> 9 \| n -> n` | `1` | `9` |
| `try (try raise Not_found with Failure _ -> "o") with Not_found -> "i"` | `i` | 異常終了 |
| 同じ形で、内側の `try` を別の関数に置く | `i` | 異常終了 |
| 同じ形で、利用者が宣言した例外を使う | `i` | 異常終了 |

### 試作

「実装すること」の 1 節から 3 節を試作し、11 本を、最適化したネイティブ、最適化を切ったネイティブ、wasm32-wasip1（Node で実行）で動かした。
9 本は、三つのどれでも正しい出力になった。
境界の表の `I1` から `I6` の行のうち、括弧の無い形を含む。

| 残る 2 本 | 試作の結果 | 理由 |
| --- | --- | --- |
| `(None \| exception Not_found) -> 1`（括弧あり） | `Not_found` が外へ出る | 試作が、括弧の中を分けない。2 節が決める |
| `match List.assoc 1 [(1, 4)] with v -> … \| exception Not_found -> …` | 例外の腕に進む | `List.assoc` が、後で宣言した `compare` を使う。[ADR 0285](0285-run-ocaml-top-level-bindings-once.md) が直す |

### 標準ライブラリへの影響

標準ライブラリの 8 個のファイルに、`exception` のパターンが 16 か所ある。
`in_channel.ml` に 8 か所、`arg.ml` に 2 か所、`buffer.ml`、`domain.ml`、`fun.ml`、`lazy.ml`、`mutex.ml`、`printexc.ml` に一つずつである。
どれも、腕のいちばん外にある。

## 実装すること

### 1. 合わない例外を投げ直す

`try e with 腕` では、書かれた腕の後に、受け取った例外を投げ直す腕を足す。
最後の腕が `_` や変数なら、足した腕には届かない。

`match` の値の腕が尽きたときの動きは、この ADR では変えない。
`Match_failure` を投げることは、別に決める（[ADR 0277](0277-assign-ocaml-mutable-fields.md) の 8 節）。

### 2. 値の腕と例外の腕を分ける

`match e with 腕` の腕を、書かれた順を保って、値の腕と例外の腕に分ける。
いちばん外の `|` で両方をつないだ腕は、両方に入れる。

```ocaml
match find k with
| Some v -> f v
| None | exception Not_found -> g ()
```

この例では、`g ()` の腕を、値の腕の列には `None` として、例外の腕の列には `Not_found` として入れる。
括弧で囲んだ `(None | exception Not_found)` も、同じに分ける。

`when` の条件と本体は、二つの列のそれぞれに下ろす。
両方の列に入る腕は、本体のコードが二つになる。

### 3. 下ろしかた

例外の腕があるとき、調べる式だけを、例外を受け取る範囲に入れる。
結果は、返った値か、投げられた例外かを示す構築子で包む。
その構築子を、範囲の外で見分け、対応する腕の列に進む。

```text
let r = try Returned(e) with ex -> Raised(ex) in
case r of
| Returned v -> 値の腕
| Raised ex  -> 例外の腕。合わなければ ex を投げ直す
```

本体は範囲の外にあるので、本体が投げた例外は、同じ `match` の例外の腕には届かない。
本体の末尾の呼び出しは、末尾の呼び出しのままである。

例外の腕が無い `match` は、今と同じに下ろす。
包む構築子も作らない。

### 4. 誤りにするもの

| 形 | 文面 |
| --- | --- |
| 例外の腕だけの `match` | `` <行>:<列>: match without a value case `` |
| いちばん外でない `exception p` | `` <行>:<列>: unsupported exception pattern `<式>` ``（0277 の 6 節の誤り） |

いちばん外でない例とは、`Some (exception Not_found)`、`try` の腕、`function` の腕、`let` のパターンである。

### 5. ほかの言語

`compile_pat_arms` が `0` を返す動きは、ほかの言語も使う。
この関数は変えず、OCaml の側で腕を足す。
ほかの言語で、合わない例外がどうなるかは、調べていない。

### 6. 文書

[仕様](../specifications.md)の OCaml の節に、例外の腕と、投げ直すことを書く。

## 実装しないこと

- 値の腕が尽きたときに `Match_failure` を投げること。
- `effect E, k -> …` の腕。
- 投げ直したときに、元の例外の位置を残すこと。

## 型とデータ構造

```rust
/// 腕のパターンと、その腕が属する `MatchCase`。
type Case<'a> = (&'a CstNode, &'a CstNode);

/// `match` の腕を、書かれた順を保って、値の腕と例外の腕に分ける。
fn split_exception_cases(cases: &CstNode) -> (Vec<Case<'_>>, Vec<Case<'_>>);
```

構築子 `Returned` と `Raised` は、欄を一つ持つ内部の構築子で、利用者の名前とは重ならない記号を付ける。

## 不変条件

- `I1`: 調べる式が例外を投げたとき、例外の腕を書かれた順に調べ、初めに合った腕の値が `match` の値になる。
- `I2`: 調べる式が値を返したとき、例外の腕は選ばれない。
- `I3`: `try` のどの腕にも合わない例外と、`match` のどの例外の腕にも合わない例外は、同じ値のまま、外の `try` か例外の腕に届く。
- `I4`: 腕の本体と `when` の条件が投げた例外は、同じ `match` の例外の腕に届かない。
- `I5`: 例外の腕を持つ `match` の、腕の本体の末尾の呼び出しは、スタックを積まない。
- `I6`: いちばん外の `|` で値と例外をつないだ腕は、どちらの場合にも選ばれる。
- `I7`: 例外の腕の無い `match` の中間表現は、この変更の前後で同じである。
- `I8`: 4 節の形は、行と桁を持つコンパイルの誤りになる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `match failwith "x" with n -> n \| exception Not_found -> 1 \| exception Failure _ -> 2` | `2` | I1 |
| `match failwith "x" with n -> n \| exception Failure s when s = "y" -> 1 \| exception _ -> 2`。文字列は `String.equal` で比べる | `2` | I1 |
| `match 1 with exception Not_found -> 9 \| n -> n` | `1` | I2 |
| 内側の `try` が `Failure _` だけを受け、`Not_found` を投げる | 外の `try` の `Not_found` の腕 | I3 |
| 内側の `match` が `exception Failure _` だけを受け、`Not_found` を投げる | 外の `try` の `Not_found` の腕 | I3 |
| 引数を持つ例外 `E 5` を、二段の `try` を通して受ける | `5` | I3 |
| `match 1 with _ -> raise Not_found \| exception Not_found -> 9` | `Not_found` が外へ出る | I4 |
| `let rec go n = match n with 0 -> 0 \| exception Not_found -> 1 \| _ -> go (n - 1)` を 1,000 万 | `0` | I5 |
| `match raise Not_found with None \| exception Not_found -> 1 \| Some n -> n`、`match None with …` | `1`、`1` | I6 |
| 例外の腕の無い `match` | 前後で同じ中間表現 | I7 |
| `match 1 with exception _ -> 2` | 誤り | I8 |
| `match Some 1 with Some (exception _) -> 2 \| _ -> 3` | 誤り | I8 |

## 受けいれ条件

- `A1`: 境界の表のプログラムが、ネイティブと wasm32-wasip1 で、最適化の有無によらず、同じ正しい出力になる。
- `A2`: 今の OCaml の試験が、全て通る。

## テスト設計

試験は `languages/ocaml/tests/adr0278.rs` に置く。

- `adr0278_i1_exception_cases_match_in_order`
- `adr0278_i2_values_skip_exception_cases`
- `adr0278_i3_unmatched_exceptions_reach_the_outer_handler`
- `adr0278_i4_bodies_are_outside_the_handler`
- `adr0278_i5_bodies_are_tail_calls`
- `adr0278_i6_or_patterns_join_values_and_exceptions`
- `adr0278_i7_matches_without_exception_cases_do_not_change`
- `adr0278_i8_misplaced_exception_patterns_are_errors`

## トレードオフ

例外の腕を持つ `match` は、調べる式を評価するたびに、構築子を一つ確保する。
例外の腕を持つ `match` を 5,000 万回実行するプログラムは、試作で 0.98 秒かかった。
例外の腕の無い `match` では 0.24 秒、同じことを `try … with` で書くと 0.28 秒である（ネイティブ、五回の利用者の CPU 時間の中央値）。
一回あたり約 14 ナノ秒の差になる。
範囲の中から腕へ直に跳ぶ形にすれば、確保は要らない。
しかし、中間表現の `Jump` が、例外を受け取る範囲を越えてよいかは決まっていない。

両方の列に入る腕は、コードが二つになる。
腕の本体を関数に分ければ一つで済むが、束縛した変数を渡す処理が要る。
`|` で値と例外をつなぐ腕の本体は短いことが多いと考え、二つにする。
これは推測で、数えていない。

## 参考文献

[^patterns]: The OCaml Manual 5.5, Chapter 11 “The OCaml language”, “Patterns”, “Exception patterns”. <https://ocaml.org/manual/5.5/patterns.html>（2026-12-24 閲覧）
