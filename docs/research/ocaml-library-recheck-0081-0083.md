# OCaml の Sys、Bigarray、構文拡張、多段別名、ファンクタ実装後のライブラリ再検査

## 概要

[ADR 0081](../adr/0081-ocaml-sys-constants-and-bigarray-primitives.md)、[ADR 0082](../adr/0082-ocaml-grammar-as-tuple-hex-ints-and-recursive-values.md)、[ADR 0083](../adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md) の受けいれ条件 `A3` を確かめるため、選定済みの OCaml 10 ライブラリについてリリースビルドのコンパイル検査を再実行した。
結果として、3 つの ADR が解消対象とした構文エラー、`Sys.big_endian` 未解決、`%caml_ba_dim_1` 未対応、`let rec seq` 未解決、`String.length` の多段別名未解決、および `Map.Make` の停止はすべて解消した。
10 ライブラリはいずれも終了コード 1 であり、残った停止箇所は `ADR 0064` で対象外とした `Format` モジュールの参照（`camlworks/dream` と `mirage/ocaml-cohttp`）、`ppx_optcomp` の `[@@if ...]` 未展開に起因する重複 `Impl`（`ocsigen/lwt`）、および `ADR 0083` で除外境界に定めた C スタブの `PrimitiveDecl` と `cppo` 未前処理ファイル（残る 7 ライブラリ）である。

## 範囲と方法

対象は [6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md) と [ADR 0064 の再検査](ocaml-stdlib-library-recheck.md) で用いた OCaml の 10 ライブラリである。
コンパイラはブランチ `subagent-OCaml-Library-Agent-self-945e221b` 上の実装（`cargo build --locked --release --manifest-path languages/ocaml/Cargo.toml` でビルドした `mimoid-ocaml`、ホスト `aarch64-apple-darwin`）を用い、2026-12-16 に計測した。
各ライブラリについて `<ライブラリ>.lenient.files`（`ocsigen_lwt` は `.files` も併測）を入力として `perl -e 'alarm <秒>; exec @ARGV' ./languages/ocaml/target/release/mimoid-ocaml $(cat <一覧>) -o /tmp/<出力>.o --emit obj --no-opt` を実行し、あわせて `camlworks/dream` で構文エラーとなっていた 3 ファイルに `--dump-cst` を単独実行した。

## 詳細

`--dump-cst` の単独検査では、`markup-1.0.3/src/html_parser.ml`、`markup-1.0.3/src/html_writer.ml`、`httpun-ws-0.2.0/lib/parse.ml` の 3 ファイルすべてが終了コード 0 で構文解析を通った。
10 ライブラリの `.lenient.files` 実行結果は次のとおりであり、比較対象の前回の最初のエラーは [ADR 0064 の再検査](ocaml-stdlib-library-recheck.md) の結果である。

| ライブラリ | 終了コード | Latin-1 の警告 | 今回の最初のエラー | 前回の最初のエラー |
| --- | ---: | ---: | --- | --- |
| `camlworks/dream` | 1 | 0 | `deps/ocaml/logs-0.10.0/src/logs.ml:21:12`: ``unresolved name `Format.pp_print_string` `` | `markup-1.0.3/src/html_parser.ml`: `syntax error` |
| `ocsigen/lwt` | 1 | 0 | `libs/ocaml/ocsigen_lwt/src/core/lwt.ml:784:13`: ``unresolved name `Lwt_dls.self_token` `` | `src/core/lwt_sequence.ml:38:25`: ``unresolved name `seq` `` |
| `janestreet/base` | 1 | 0 | `libs/ocaml/janestreet_base/md5/src/md5_lib.ml:21:1`: ``unsupported declaration `PrimitiveDecl` `` | `md5/src/md5_lib.ml:14:11`: ``unresolved name `String.length` `` |
| `mirage/irmin` | 1 | 0 | `deps/ocaml/bigstringaf-0.10.0/lib/bigstringaf.ml:19:1`: ``unsupported declaration `PrimitiveDecl` `` | `bigstringaf-0.10.0/lib/bigstringaf.ml:11:16`: ``unsupported external `%caml_ba_dim_1` `` |
| `mirage/ocaml-cohttp` | 1 | 0 | `deps/ocaml/base64-3.5.2/src/base64.ml:90:22`: ``unresolved name `Format.ksprintf` `` | `base64-3.5.2/src/base64.ml:73:6`: ``unresolved name `Sys.big_endian` `` |
| `owlbarn/owl` | 1 | 0 | `deps/ocaml/integers-0.8.0/src/unsigned.ml:9:1`: ``unsupported declaration `PrimitiveDecl` `` | `integers-0.8.0/src/unsigned.ml:9:1`: ``unsupported declaration `PrimitiveDecl` `` |
| `janestreet/core` | 1 | 1 | `deps/ocaml/basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` | `basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` |
| `janestreet/bonsai` | 1 | 1 | `deps/ocaml/ppxlib-0.39.0/astlib/location.ml`: `syntax error` | `ppxlib-0.39.0/astlib/location.ml`: `syntax error` |
| `janestreet/hardcaml` | 1 | 1 | `deps/ocaml/ppxlib-0.39.0/astlib/location.ml`: `syntax error` | `ppxlib-0.39.0/astlib/location.ml`: `syntax error` |
| `janestreet/incremental` | 1 | 1 | `deps/ocaml/basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` | `basement-git/src/blocking_sync.ml:1:1`: ``unsupported declaration `PrimitiveDecl` `` |

[ADR 0081](../adr/0081-ocaml-sys-constants-and-bigarray-primitives.md) が対象とした 2 件はどちらも解消した。
`mirage/ocaml-cohttp` では `base64.ml` の 73 行目の `Sys.big_endian` を通過して 90 行目の `Format.ksprintf` まで進み、`mirage/irmin` では `bigstringaf.ml` の 11 行目の `%caml_ba_dim_1` を通過して 19 行目の C スタブ宣言（`PrimitiveDecl`）まで進んだ。

[ADR 0082](../adr/0082-ocaml-grammar-as-tuple-hex-ints-and-recursive-values.md) が対象とした構文と再帰値束縛も解消した。
`camlworks/dream` は 3 つの構文エラーを通過して `logs.ml` の `Format.pp_print_string` まで進み、`ocsigen/lwt` は `lwt_sequence.ml` の 38 行目の `let rec seq` と `lwt_storage.ml` の `Map.Make(Int)` を通過して `lwt.ml` の 784 行目の `Lwt_dls.self_token` まで進んだ（`ocsigen_lwt.files` の 16 ファイルでも同じ行で停止することを確認した）。
`Lwt_dls.self_token` は、`lwt_dls.ml` が `ppx_optcomp` の `[@@if ocaml_version ...]` 属性により同名の `module Impl = struct ... end` を二つ並べてから `include Impl` を行う未前処理ファイルであるために起きている。

[ADR 0083](../adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md) が対象とした多段モジュール別名とファンクタも機能し、`janestreet/base` では `md5_lib.ml` の 14 行目の `String.length`（`module String = String0; include String` の連鎖）が解決し、21 行目の C スタブ `caml_obj_dup`（`PrimitiveDecl`）まで進んだ。
残る `owlbarn/owl`、`janestreet/core`、`janestreet/incremental` の `PrimitiveDecl` 停止と、`janestreet/bonsai`、`janestreet/hardcaml` の `ppxlib-0.39.0/astlib/location.ml` 構文エラーは、いずれも `ADR 0083` が定めた C スタブおよび `cppo` 未展開ファイルの除外境界に一致する。

## 再現と参考文献

再実行の環境は `aarch64-apple-darwin` 上の `mimoid-ocaml` リリースビルドであり、入力の一覧は作業ディレクトリの `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/ocaml/*.lenient.files` と `ocsigen_lwt.files` を使った。

- [ADR 0064 の再検査](ocaml-stdlib-library-recheck.md)
- [ADR 0081](../adr/0081-ocaml-sys-constants-and-bigarray-primitives.md)
- [ADR 0082](../adr/0082-ocaml-grammar-as-tuple-hex-ints-and-recursive-values.md)
- [ADR 0083](../adr/0083-ocaml-module-reexports-functors-and-c-stub-boundaries.md)
