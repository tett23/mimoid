# ADR 0064: OCaml の標準のライブラリを OCaml のソースから下ろし、`external` を mimoid の組み込みの演算に置き換え、局所の `open` を下ろす

Status: superseded [{"part":"`Printf` と `Format` の書式の関数を、名前の照合で下ろす決定に、書式の読みかたと変換を足すこと","by":["docs/adr/0256-follow-ocaml-printf-formats.md"],"kind":"supplement"},{"part":"`external` の表に、可変フィールドを扱う `%atomic_*_loc` を足すこと","by":["docs/adr/0277-assign-ocaml-mutable-fields.md"],"kind":"supplement"},{"part":"`external` の表のうち、比較の演算の中身","by":["docs/adr/0286-compare-ocaml-values-by-structure.md"],"kind":"replace"},{"part":"標準ライブラリのソースに、`.mli` も取り込むこと","by":["docs/adr/0314-match-ocaml-arguments-by-label.md"],"kind":"supplement"}]

## 文脈

OCaml のフロントエンドは、標準のライブラリのモジュール（`List`、`String` など）の名前を `STDLIB_MODULES`（`languages/ocaml/src/lower.rs` 41-104 行）に並べ、その `open`、`let open`、`module U = M` を読み飛ばす。
関数の本体は持たず、名前で照合する組み込みの関数は 26 個しか無い（`lower_builtin_call`、1597-1756 行）。
例外（`Not_found`、`Failure` など）も定義していない。
選んだ OCaml のライブラリは、標準のライブラリを大量に使うので、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `unresolved name` で止まる。

[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) は、Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換えると決めた。
OCaml の標準のライブラリも、OCaml のソースで書かれ、C の実装と組み込みの演算を `external` で名指す。

この ADR は、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) と同じ作りで、OCaml の標準のライブラリを ocaml/ocaml のソースから下ろす。
あわせて、検査で見つかった局所の `open`（`M.( ... )`）と、二つの構文の不足を足す。

## 調査した事項

検査に使う OCaml のファイル（`.lenient.files` の和集合、2,421 個、696,134 行）で、`<モジュール>.<名前>` の形の参照を grep で数えた。
多いモジュールは、`List`（6,147）、`Array`（3,298）、`String`（2,993）、`Printf`（2,036）、`Option`（1,848）、`Bytes`（1,624）、`Map`（1,620）、`Hashtbl`（1,302）である。
多い名前は、`List.map`（2,394）、`Printf.sprintf`（1,738）、`Array.length`（999）、`Option.map`（883）、`String.length`（880）である。
例外は、`Not_found`（379）、`Invalid_argument`（198）、`Failure`（172）、`Exit`（59）、`End_of_file`（46）が多い。

ocaml/ocaml の `stdlib/` の 71 個の `.ml` ファイルは、`external` の宣言を 650 個持ち、そのうち 501 個はファイルの最上位にある。
宣言の最初の文字列で分けると、293 個は `%` で始まるコンパイラの組み込みの演算（`%identity` など）、357 個は `caml_` で始まる C の実装であり、ほかの形は無い。
`list.ml`、`map.ml`、`set.ml`、`option.ml`、`result.ml`、`seq.ml`、`format.ml`、`printf.ml` などは、`external` を一つも持たない。
`int.ml`、`int64.ml`、`float.ml`、`obj.ml` などの数と表現のモジュールは、`external` が多い。
OCaml の標準のライブラリは、リンクの特例を付けた GNU LGPL 2.1 で配布されている（ocaml/ocaml の `stdlib/list.ml` 10-12 行、`LICENSE` 1-17 行）。
特例は、標準のライブラリの一部を含む実行ファイルを、好きな条件で配布することを許す。

最新の検査で、OCaml のライブラリの最初のエラーのうち、次の三つはこの ADR の範囲である。

- `Bigarray.(Array1.create char c_layout size)`（bigstringaf の `lib/bigstringaf.ml` 6 行）の局所の `open` を下ろさないので、`Bigarray.char` が `unresolved name` になる。同じ形を使うファイルは 5 個ある。
- `match xs with x as y :: z -> ...` のように、`as` の後に `::` が続くパターンを、文法が読まない（psq の `src/psq.ml` 324-326 行）。同じ形を使うファイルは 2 個ある。
- `g ~_:x` のように、名前の無いラベルの引数を、文法が読まない（int_repr の `src/int_repr.ml`）。同じ形を使うファイルは 5 個ある。

ppxlib の `astlib/location.ml` の構文エラーは、cppo 風の前処理（`(*IF_AT_LEAST 503 ... *)`）を前提とするソースであり、素の OCaml として正しくない。
これは mimoid の不足ではなく、検査の対象の選び方の問題として扱う。

## 実装すること

### 標準のライブラリのソース

ocaml/ocaml の最新のリリースの版のタグを一つ選び、その `stdlib/` のうち、選んだライブラリが使うモジュールのソース（`.ml`）を、`languages/ocaml/lib/` に置く。
選んだ版とコミットは、置いたソースに添える `NOTICE` に書き、ライセンス（リンクの特例を付けた LGPL 2.1）の全文を `LICENSE` として添える。
`mimoid-ocaml` は、このソースを実行ファイルに埋め込み、入力が使うモジュールと、暗黙に開く `Stdlib` を、[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の入力に足して下ろす。
入力に同じ名前のモジュールがあれば、入力を使う。
今の下ろしが名前で照合する組み込みの関数のうち、埋め込んだ標準のライブラリに定義があるものは照合をやめ、その定義を使う。
ただし、`Printf` と `Format` の書式の関数（`Printf.sprintf`、`Printf.printf` など）は、標準のライブラリの実装が GADT と `Obj` を使う `CamlinternalFormat` に依るので、その下ろしができるまで今の照合を残す。
[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の `STDLIB_MODULES` による読み飛ばしは、埋め込んだソースに無いモジュールにだけ当てはめる。
これは [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の決まりの一部を置き換えるので、採択のときに [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) のステータスに記録する。

### `external` の置き換え

埋め込んだソースの `external` は、宣言の文字列（`"%identity"`、`"caml_string_length"` など）で、mimoid の組み込みの演算の表を引いて下ろす。
`%` で始まる演算は、OCaml のコンパイラの意味（`%identity` は恒等、`%field0` は最初の欄など）に合わせる。
`caml_` で始まる演算は、ocaml/ocaml の `runtime/` の C の実装を意味の拠りどころにする。
表に無い `external` は、定義では止めず、その `external` を呼ぶ式を下ろすときに `` <ファイル>:<行>:<列>: unsupported external `<文字列>` `` のエラーにする。

表に入れる演算は、使う数の多い順に足す。

1. `%identity` などの表現の演算と、整数、文字、真偽の演算
2. 文字列とバイト列（`String`、`Bytes`、`Buffer`）
3. 配列（`Array`）とハッシュ表（`Hashtbl` の `caml_hash`）
4. 固定幅の整数と浮動小数点数（`Int32`、`Int64`、`Float`）
5. 例外と `Printexc`、`Lazy`、`Obj`
6. 入出力（`Stdlib` の `print_*`、`Printf` の出力の先）。[ADR 0018](0018-host-effects-metering-and-embed-abi.md) のホストの効果を通す

入力のファイル（選んだライブラリと依存）の `external` は、表を引かない。
`%` で始まるコンパイラの組み込みの演算だけは、入力のファイルでも同じ表を引く。
`%` の演算は他の言語のコードではなく OCaml のコンパイラの組み込みの演算なので、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) が入力の `extern` を全て報告するのと違い、表で下ろす。
`caml_` で始まるものなど、C の実装を名指す `external` は、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言として報告する。
選んだライブラリの検査では、これを他の言語のコードとして数える。

### 例外

`Not_found`、`Failure`、`Invalid_argument`、`End_of_file`、`Division_by_zero` などは、OCaml のコンパイラが定義する例外である（ocaml/ocaml の `typing/predef.ml` 217-229 行）。
`stdlib.ml` は、これらを `exception Not_found = Not_found` の形で出し直すだけである（`stdlib/stdlib.ml` 33-44 行）。
そこで、これらの例外は mimoid の組み込みの構築子として定義し、`stdlib.ml` の `exception X = X` は、その構築子の別名として下ろす。
`Exit` のように `stdlib.ml` が定義する例外（`stdlib/stdlib.ml` 32 行）は、ほかの構築子と同じく [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の名前の表に載せる。
`raise` と `try ... with` は、今の例外の下ろしを使う。

### 局所の `open`

`M.( e )`、`M.[ e ]`、`M.[| e |]`、`M.{ e }` は、それぞれ `let open M in ( e )`、`let open M in [ e ]`、`let open M in [| e |]`、`let open M in { e }` と同じに下ろす。
文法は、これらの形をすでに読む（`OCaml.hpeg` 462-467 行）。
下ろしは、今の `let open M in e` の下ろし（`lower.rs` 2010 行から）を使う。
[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) の決まりのとおり、内側で見つかった名前は外側の同じ名前を隠し、`M` の名前は `e` の中だけで効く。

### 構文

文法（`languages/ocaml/grammar/OCaml.hpeg`）に、次の二つを足す。

- `as` の別名の後に `::` が続くパターン。OCaml と同じく、`p as x :: z` を `(p as x) :: z` と読む。OCaml の文法では `as` の後に識別子しか来ないので、`p as x` をまとめてから `::` の左に置く（ocaml/ocaml の `parsing/parser.mly` 3044 行、3052 行）。
- 名前の無いラベルの引数 `~_:e` と `?_:e`。OCaml の字句解析は `~_:` を名前が `_` のラベルとして読む（`parsing/lexer.mll` 462 行、527 行）が、mimoid の `LidTok` は `_` だけの名前を除く（`OCaml.hpeg` 807-808 行）。ppx_sexp_message などの拡張の中で使われるので、構文解析だけを通し、拡張のノードの下ろしは今と同じ扱いにする。

## 実装しないこと

- C の実装を名指す、入力のファイルの `external` の実装。
- `Unix`、`Thread`、`Str`、`Dynlink` など、C の実装を持つ配布物のライブラリ。
- `Domain` の並列の実行。`Domain.DLS` などは、一つのドメインだけで動くものとして、表に入れるかを実装の時に決める。
- ppx の展開と、cppo などの前処理。前処理を前提とするファイルは、検査の対象から外し、外した理由を記録する。

## 不変条件

- `I1`: `List.map`、`Printf.sprintf`、`Option.map` などの標準のライブラリの関数を使うプログラムは、`unresolved name` にならずに下ろせる。
- `I2`: 表にある `external` を呼ぶ式は、OCaml の実装と同じ結果を出す。
- `I3`: 表に無い `external` は、定義では止まらず、呼ぶ式でだけ `unsupported external` のエラーになる。
- `I4`: 入力に同じ名前のモジュールがあると、埋め込んだ標準のライブラリより入力を使う。
- `I5`: 入力のファイルの `%` の `external` は表で下ろし、`caml_` などの `external` は [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の下ろせない宣言として報告する。
- `I6`: `Stdlib` の例外は、`raise` と `try ... with` で使える。
- `I7`: `M.( e )` は `let open M in ( e )` と同じ結果になる。
- `I8`: `p as x :: z` は構文解析を通って OCaml と同じ意味で下ろし、`~_:e` は構文解析を通る。
- `I9`: 既存のテストのプログラムは、プログラムを変えずに同じ出力を出す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `print_string (String.concat "," (List.map string_of_int [1; 2; 3]))` | `1,2,3` | `I1` |
| `Printf.printf "%d-%s\n" 42 "x"` | `42-x` | `I1` |
| `print_int (String.length "abc")` | `3` | `I2` |
| 表に無い `external` を持つモジュールを使い、その `external` を呼ばない | 下ろせる | `I3` |
| 同じ `external` を呼ぶ | `unsupported external` | `I3` |
| 入力に `list.ml` を置く | 入力の定義を使う | `I4` |
| 入力のファイルの `external id : 'a -> 'a = "%identity"` と `print_int (id 42)` | `42` | `I5` |
| 入力のファイルの `external f : int -> int = "my_c_stub"` | `unsupported declaration` | `I5` |
| `try raise Not_found with Not_found -> print_string "nf"` | `nf` | `I6` |
| `print_int List.(length [1; 2])` | `2` | `I7` |
| `match [1; 2] with x as y :: _ -> print_int (x + y) \| [] -> ()` | `2` | `I8` |
| `let v = [%message "x" ~_:(1)]` を含むソース（int_repr の形） | 構文解析を通る（`--dump-cst` が 0 で終わる） | `I8` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストが通る。
- `A2`: 既存のテストが、テストのプログラムを変えずに全て通る。
- `A3`: 選んだライブラリの検査を回し直し、標準のライブラリの名前の `unresolved name`、局所の `open`、境界の表の二つの構文で止まるライブラリが無くなったかを、`docs/research/` の新しい文書に記録する。

## テスト設計

`languages/ocaml/tests/` に、境界の表の行ごとに一つのテストを先に書き、失敗することを確かめてから実装する。
テストの名前は `adr0064_i7_local_open_resolves_names_in_the_opened_module` のように、ADR の番号と不変条件の番号で始める。
`I2` は、表に入れた演算ごとに、OCaml の実装の境界の値（0、負の数、あふれ、空の文字列）の結果と比べる。
出力を確かめる行は、ネイティブと Wasm の両方で動かす。
`A3` は手で動かして確かめる。

## トレードオフ

標準のライブラリを OCaml のソースから下ろす作りは、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) の Koka と同じ理由で選ぶ。
`List`、`Map`、`Format` などの多くのモジュールは `external` を持たないので、書き直さずに使える。
代わりに、OCaml の版を上げるたびに、`external` の表と照らす必要がある。

LGPL のソースを mimoid のリポジトリに置き、実行ファイルに埋め込むことになる。
リンクの特例は、標準のライブラリの一部を含む実行ファイルを好きな条件で配布することを許すので、mimoid でコンパイルしたプログラムの配布に条件は付かない。
`mimoid-ocaml` そのものの配布には、LGPL の条件（ソースの入手の方法の明示など）が当てはまると推測する。
この推測は、採択の前にメンテナーが確かめる。

## 参考文献

- [ADR 0018](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- ocaml/ocaml `fa9d197`（5.7.0+dev0）の `stdlib/`、`LICENSE`。リリースの版は実装の時に選ぶ
- 調べた版: tett23/mimoid `fd48c6c` の `languages/ocaml/src/lower.rs`、`languages/ocaml/grammar/OCaml.hpeg`
