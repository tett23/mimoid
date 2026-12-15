# 深い構文木と UTF-8 でないソースを受け付けた後のライブラリの検査

## 概要

[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の受けいれ条件 `A3` を確かめるため、[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) を入れたコンパイラで、ADR の調査で止まった OCaml の 10 個と F# の 1 個のライブラリを同じ言語の依存と一緒にコンパイルし直した。
11 個とも、構文木の JSON の入れ子の段数と、ファイルの符号化では止まらなくなった。
11 個とも終了コードは 1 のままだが、止まった理由は、構文エラー、解決できない名前、下ろせない宣言のいずれかに変わった。
したがって、`A3` の条件（構文木の段数とファイルの符号化で止まるライブラリが無くなること）は満たされた。

## 再現の条件

コンパイラは、ブランチ `impl/adr-0059` のコミット `0e4f7db` から `cargo build --release` で作った `mimoid-ocaml` と `mimoid-fsharp` である。
`libpeghs` は `0.1.0-rc10`、ホストは `aarch64-apple-darwin` である。
入力のファイルの並びは、[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の調査で使ったものと同じ、ライブラリごとの一覧（OCaml は `<ライブラリ>.lenient.files`、F# は `<ライブラリ>.files`）である。
各ライブラリについて、次のコマンドを 2026-12-15 に動かした。

```sh
perl -e 'alarm 1800; exec @ARGV' <コンパイラ> $(cat <一覧>) -o a3_<ライブラリ>.o --emit obj --no-opt
```

## 結果

表の「最初のエラー」は、Latin-1 の警告を除いた標準エラーの最初の行を、パスを短くして載せたものである。
構文エラーの行は、`libpeghs` のエラーの `rendered` を添えずにファイルだけを示した。

| ライブラリ | 終了コード | Latin-1 の警告 | 最初のエラー |
| --- | --- | --- | --- |
| camlworks_dream | 1 | 0 | `psq-0.2.1/src/psq.ml: syntax error` |
| ocsigen_lwt | 1 | 0 | `src/core/lwt_dls.ml:7:22: unresolved name Domain.DLS.new_key` |
| janestreet_base | 1 | 0 | `md5/src/md5_lib.ml:4:13: unresolved name Digest.string` |
| mirage_irmin | 1 | 0 | `bigstringaf-0.10.0/lib/bigstringaf.ml:6:43: unresolved name char` |
| mirage_ocaml-cohttp | 1 | 0 | `base64-3.5.2/src/base64.ml:27:23: unresolved name Division_by_zero` |
| owlbarn_owl | 1 | 0 | `integers-0.8.0/src/unsigned.ml:9:1: unsupported declaration PrimitiveDecl` |
| janestreet_core | 1 | 1 | `int_repr-git/src/int_repr.ml: syntax error` |
| janestreet_bonsai | 1 | 1 | `ppxlib-0.39.0/astlib/location.ml: syntax error` |
| janestreet_hardcaml | 1 | 1 | `int_repr-git/src/int_repr.ml: syntax error` |
| janestreet_incremental | 1 | 1 | `int_repr-git/src/int_repr.ml: syntax error` |
| fslaborg_Deedle | 1 | 1 | `src/Deedle/FSharp.Data/Net/Http.fs: syntax error` |

[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の調査で `JSON nesting depth exceeds maximum 512` で止まった 6 個は、別のファイルの構文エラーか、名前と宣言の下ろしで止まった。
11 個の標準エラーのどれにも、`nesting depth`、`valid UTF-8`、`overflow` の語は現れなかった。

`stream did not contain valid UTF-8` で止まった 5 個は、Latin-1 として読んだファイルに警告を一度ずつ出し、その先へ進んだ。
警告を出したファイルは、Jane Street core の `core/src/bigbuffer.ml`（依存の版と、core 自身の版）と、Deedle の `src/Deedle/Vectors/VirtualVector.fs` で、[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の調査で見つけた 3 個と一致する。
構文エラーで止まったファイルは、どれも警告を出していないので、UTF-8 として読んだファイルである。

## 残った課題

11 個のライブラリは、まだコンパイルを終えられない。
止まった理由は、OCaml と F# の文法が読まない構文、OCaml の標準のライブラリの名前（`Domain.DLS`、`Digest`、`char`、`Division_by_zero`）、`external` の宣言であり、[ADR 0059](../adr/0059-deep-syntax-trees-and-non-utf8-sources-in-language-frontends.md) の範囲の外である。
