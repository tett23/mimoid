# OCaml の標準のライブラリ、局所の `open`、二つの構文を入れた後のライブラリの検査

## 概要

[ADR 0064](../adr/0064-ocaml-standard-library-from-source-and-local-opens.md) の受けいれ条件 `A3` を確かめるため、選んだ OCaml の 10 個のライブラリについてコンパイル検査を回し直した。
問いは、埋め込んだ標準のライブラリの名前の `unresolved name`、局所の `open`、境界の表の二つの構文（`p as x :: z` と `~_:e`）で止まるライブラリが無くなったかである。
結果として、10 個のどれでも、前回の検査でこれらが原因だった箇所と、`psq.ml` および `int_repr.ml` の構文エラーは無くなった。
10 個とも終了コードは 1 であり、残った `unresolved name` は埋め込んでいない `Sys` の参照（`Sys.big_endian`）と、入力自身が `String` を定義して標準の `String` を隠した `janestreet/base` の `String.length` である。

## 範囲と方法

対象は、[6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)で選んだ OCaml の 10 個のライブラリ（`camlworks/dream`、`ocsigen/lwt`、`janestreet/base`、`mirage/irmin`、`mirage/ocaml-cohttp`、`owlbarn/owl`、`janestreet/core`、`janestreet/bonsai`、`janestreet/hardcaml`、`janestreet/incremental`）である。
コンパイラは、ブランチ `impl/adr-0064` のコミット `c1d6d93` を `libpeghs` `0.1.0-rc10` で `cargo build --locked --release --manifest-path languages/ocaml/Cargo.toml` によりビルドした `mimoid-ocaml` であり、ホストは `aarch64-apple-darwin`（macOS）である。

入力のファイルの並びは、[深い構文木と UTF-8 でないソースを受け付けた後のライブラリの検査](deep-cst-and-non-utf8-library-recheck.md)と同じく、ライブラリごとの `<ライブラリ>.lenient.files` を使った。
`ocsigen_lwt` については、空でない `.files` も存在するが、そちらでも同じ結果になることを別に確かめた。
コマンドはライブラリごとに `perl -e 'alarm <秒>; exec @ARGV' mimoid-ocaml $(cat <一覧>) -o <出力>.o --emit obj --no-opt` を 2026-12-15 に動かした [P6]。
最初に上限 600 秒で 10 個を回し、`janestreet_incremental` だけ 600 秒で打ち切り（終了コード 142）になったため、上限 1800 秒で回し直した [P6]。
あわせて、`psq-0.2.1/src/psq.ml` と `int_repr-git/src/int_repr.ml` は単独で `mimoid-ocaml --dump-cst` を実行し、構文解析を通ることを確かめた [P6]。

## 詳細

10 個のライブラリは、上限 1800 秒の範囲で全て終了コード 1 で終わった [P6]。
次の表では、Latin-1 の警告を除いた標準エラーの最初のエラーを、前回の[深い構文木と UTF-8 でないソースを受け付けた後のライブラリの検査](deep-cst-and-non-utf8-library-recheck.md) [P4] と比べる。

| ライブラリ | 終了コード | Latin-1 の警告 | 今回の最初のエラー | 前回の最初のエラー |
| --- | ---: | ---: | --- | --- |
| `camlworks/dream` | 1 | 0 | `deps/ocaml/markup-1.0.3/src/html_parser.ml`: `syntax error` | `psq-0.2.1/src/psq.ml: syntax error` |
| `ocsigen/lwt` | 1 | 0 | `libs/ocaml/ocsigen_lwt/src/core/lwt_sequence.ml:38:25`: ``unresolved name `seq` `` | `src/core/lwt_dls.ml:7:22: unresolved name Domain.DLS.new_key` |
| `janestreet/base` | 1 | 0 | `libs/ocaml/janestreet_base/md5/src/md5_lib.ml:14:11`: ``unresolved name `String.length` `` | `md5/src/md5_lib.ml:4:13: unresolved name Digest.string` |
| `mirage/irmin` | 1 | 0 | `deps/ocaml/bigstringaf-0.10.0/lib/bigstringaf.ml:11:16`: ``unsupported external `%caml_ba_dim_1` `` | `bigstringaf-0.10.0/lib/bigstringaf.ml:6:43: unresolved name char` |
| `mirage/ocaml-cohttp` | 1 | 0 | `deps/ocaml/base64-3.5.2/src/base64.ml:73:6`: ``unresolved name `Sys.big_endian` `` | `base64-3.5.2/src/base64.ml:27:23: unresolved name Division_by_zero` |
| `owlbarn/owl` | 1 | 0 | `deps/ocaml/integers-0.8.0/src/unsigned.ml:9:1`: ``unsupported declaration `PrimitiveDecl` `` | `integers-0.8.0/src/unsigned.ml:9:1: unsupported declaration PrimitiveDecl` |
| `janestreet/core` | 1 | 1 | `deps/ocaml/basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` | `int_repr-git/src/int_repr.ml: syntax error` |
| `janestreet/bonsai` | 1 | 1 | `deps/ocaml/ppxlib-0.39.0/astlib/location.ml`: `syntax error` | `ppxlib-0.39.0/astlib/location.ml: syntax error` |
| `janestreet/hardcaml` | 1 | 1 | `deps/ocaml/ppxlib-0.39.0/astlib/location.ml`: `syntax error` | `int_repr-git/src/int_repr.ml: syntax error` |
| `janestreet/incremental` | 1 | 1 | `deps/ocaml/basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` | `int_repr-git/src/int_repr.ml: syntax error` |

前回の調査で [ADR 0064](../adr/0064-ocaml-standard-library-from-source-and-local-opens.md) が対象とした原因は、全て最初のエラーから消えた。
`camlworks/dream` の `psq.ml`（`p as x :: z`）と、`janestreet/core`、`janestreet/hardcaml`、`janestreet/incremental` の `int_repr.ml`（`~_:e`）は構文解析を通った。
`ocsigen/lwt` の `Domain.DLS.new_key`、`janestreet/base` の `Digest.string`、`mirage/irmin` の局所の `open` `Bigarray.(Array1.create char c_layout size)`、`mirage/ocaml-cohttp` の `Division_by_zero` も解決した [P4][P6]。

しかし、標準のライブラリに関係する次の二つの `unresolved name` は別の理由で残った。
一つ目は `mirage/ocaml-cohttp` の `Sys.big_endian` であり、`Sys` はテンプレートの `sys.ml.in` しか無いため埋め込んでおらず（`languages/ocaml/lib/NOTICE` 24-25 行 [P3]）、[ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md) の `STDLIB_MODULES` による読み飛ばしは `open`、`let open`、`module U = M` だけを対象とするので修飾した参照は解決しない [P1]。
二つ目は `janestreet/base` の `String.length` であり、入力の `janestreet_base/src/string.ml` がモジュール名 `String` を取って [ADR 0064](../adr/0064-ocaml-standard-library-from-source-and-local-opens.md) の `I4` により埋め込んだ `String` を隠したうえで、自身は `module String = String0` の直後に `include String`（別名経由の `include`）で中身を取り込むために未解決になった [P2][P5]。
どちらも、埋め込んだ標準のライブラリのモジュールに定義が欠けているからではない。

残りの最初のエラーも、[ADR 0064](../adr/0064-ocaml-standard-library-from-source-and-local-opens.md) の範囲の外である [P2]。
`camlworks/dream` の `html_parser.ml` と `janestreet/bonsai` および `janestreet/hardcaml` の `ppxlib-0.39.0/astlib/location.ml` は構文エラー（`ppxlib` は cppo 風の前処理を前提とする）である。
`ocsigen/lwt` の `lwt_sequence.ml` は `let rec seq = {prev = seq; next = seq}` の再帰的な値の束縛であり、`mirage/irmin` の `%caml_ba_dim_1` は表に無い `external` の報告（`I3`）であり、`owlbarn/owl` と `janestreet/core` と `janestreet/incremental` の `PrimitiveDecl` は入力の C の `external` の報告（`I5`）である [P2]。

## 再現と残る問い

再現の環境は `mimoid` コミット `c1d6d93`、`libpeghs` `0.1.0-rc10`、`aarch64-apple-darwin` である。
入力の一覧は作業用の一時ディレクトリ `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/ocaml/` の `.lenient.files`（計 4,142 ファイル、うち重複を含む）であり、`ocsigen_lwt` の `.files`（16 ファイル）でも `lwt_sequence.ml:38:25` で止まることを確かめた [P6]。
`janestreet/incremental` は 600 秒の打ち切りで時間切れになり、1800 秒の打ち切りでは約 9 分 3 秒で `blocking_sync.ml` のエラーに到達した [P6]。

最初のエラーで停止する仕組みのため、各ライブラリの後半のファイルに存在する未知の構文エラーや未定義の名前の全量は、この検査だけでは測れていない。
`janestreet/base` で `include` がローカルのモジュール別名を辿らない点と、`Sys` の定数を埋め込むかは、今後の別の ADR の検討事項である。

## 参考文献

- [P1] mimoid リポジトリの仕様書、[docs/specifications.md](../specifications.md)（コミット `c1d6d93`、263-287 行、2026-12-15 確認）。
- [P2] mimoid [ADR 0064](../adr/0064-ocaml-standard-library-from-source-and-local-opens.md)（コミット `c1d6d93`、32-39 行、105-144 行、2026-12-15 確認）。
- [P3] OCaml 標準ライブラリ同梱の覚書、[languages/ocaml/lib/NOTICE](../../languages/ocaml/lib/NOTICE)（コミット `c1d6d93`、1-26 行、2026-12-15 確認）。
- [P4] 前回の再検査記録、[deep-cst-and-non-utf8-library-recheck.md](deep-cst-and-non-utf8-library-recheck.md)（コミット `c1d6d93`、26-50 行、2026-12-15 確認）。
- [P5] `janestreet/base` の `md5_lib.ml`（1-27 行）、`string.ml`（1-20 行）、`string0.ml`（1-65 行）（`/private/tmp/claude-501/s/969936789140/scratchpad/libs/ocaml/janestreet_base/`、2026-12-15 参照）。
- [P6] `mimoid-ocaml` による 10 ライブラリの `--emit obj --no-opt` 実行結果（2026-12-15 計測）。
