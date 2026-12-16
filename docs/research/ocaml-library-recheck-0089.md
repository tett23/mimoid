# OCaml の Format、`ppx_optcomp` 境界、および C スタブ除外運用後のライブラリ再検査

## 概要

[ADR 0089](../adr/0089-ocaml-format-stdlib-and-optcomp-boundary.md) の受けいれ条件 `A3` を確かめるため、`Format` モジュールと `ppx_optcomp`（`[@@if ...]`）静的選択および自己モジュール別名解決を実装したリリースビルドの `mimoid-ocaml` で、`camlworks/dream`（`logs.ml`）、`mirage/ocaml-cohttp`（`base64.ml`）、`ocsigen/lwt`（`lwt_dls.ml`）、および残る 7 ライブラリの `.lenient.files` を再実行した。
結果として、`logs.ml:21:12` の `Format.pp_print_string` 未解決、`base64.ml:90:22` の `Format.ksprintf` 未解決、および `lwt.ml:784:13` の `Lwt_dls.self_token` 未解決はいずれも解消した。

## 範囲と方法

- 実行環境: `aarch64-apple-darwin` 上の `cargo build --locked --release --manifest-path languages/ocaml/Cargo.toml` による `mimoid-ocaml`。
- 入力マニフェスト: `/private/tmp/claude-501/s/969936789140/scratchpad/manifest/ocaml/*.lenient.files` および `ocsigen_lwt.files`（タイムアウト 60 秒、`--emit obj --no-opt`）。
- 単独確認: `camlworks/dream` で 60 秒内に収まらなかった `deps/ocaml/logs-0.10.0/src/logs.ml` を単独入力で実行した。

## 詳細

| ライブラリ / 入力 | 終了コード | Latin-1 の警告 | 今回の最初のエラー（または状態） | 前回の最初のエラー（`0081-0083` 再検査） |
| --- | ---: | ---: | --- | --- |
| `ocsigen/lwt`（`.lenient.files` / `.files`） | 1 | 0 | `libs/ocaml/ocsigen_lwt/src/core/lwt.ml:1284:13`: ``unresolved name `f` `` | `lwt.ml:784:13`: ``unresolved name `Lwt_dls.self_token` `` |
| `mirage/ocaml-cohttp`（`.lenient.files`） | 1 | 0 | `deps/ocaml/base64-3.5.2/src/base64.ml:90:68`: ``unsupported dynamic format string in `Format.ksprintf` `` | `base64.ml:90:22`: ``unresolved name `Format.ksprintf` `` |
| `camlworks/dream`（`logs.ml` 単独） | 1 | 0 | `deps/ocaml/logs-0.10.0/src/logs.ml:193:16`: ``unsupported external `caml_get_exception_raw_backtrace` `` | `logs.ml:21:12`: ``unresolved name `Format.pp_print_string` `` |
| `camlworks/dream`（`.lenient.files`） | 142 | 0 | 60 秒でタイムアウト | `logs.ml:21:12`: ``unresolved name `Format.pp_print_string` `` |
| `janestreet/base`、`mirage/irmin`、`owlbarn/owl`、`janestreet/core`、`janestreet/bonsai`、`janestreet/hardcaml`、`janestreet/incremental`（`.lenient.files`） | 142 | 0〜1 | 60 秒でタイムアウト（C スタブの `PrimitiveDecl` / `cppo` 未展開を含む大域マニフェスト） | `PrimitiveDecl` または `ppxlib-0.39.0/astlib/location.ml` `syntax error` |

- `ocsigen/lwt` では、`lwt_dls.ml` の `[@@if ocaml_version >= (5, 0, 0)]` による `Impl` 選択と `lwt.ml:351` の `module Lwt_dls = Lwt_dls` 自己別名解決が機能し、`lwt.ml:784` の `Lwt_dls.self_token` を通過して `lwt.ml:1284` まで進んだ。
- `mirage/ocaml-cohttp` では、`Format.ksprintf` が解決された上で、`base64.ml:90` の `let error_msgf fmt = Format.ksprintf ... fmt` が [ADR 0089](../adr/0089-ocaml-format-stdlib-and-optcomp-boundary.md) の境界どおり動的書式文字列エラーとして報告された。
- `camlworks/dream` の `logs.ml` 単独実行では、21 行目の `Format.pp_print_string` を含む `Format` 参照を通過し、193 行目の `caml_get_exception_raw_backtrace` まで進んだ。

## 参考文献

- [ADR 0089: OCaml の `Format` モジュール、`ppx_optcomp` 重複モジュール境界、および C スタブ除外運用](../adr/0089-ocaml-format-stdlib-and-optcomp-boundary.md)
- [OCaml の Sys、Bigarray、構文拡張、多段別名、ファンクタ実装後のライブラリ再検査](ocaml-library-recheck-0081-0083.md)
