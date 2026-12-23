# ADR 0089: OCaml の `Format` モジュール、`ppx_optcomp` 重複モジュール境界、および C スタブ除外運用

Status: superseded [{"part":"`Format` の書式を `Printf` と同じ組み込みで展開する決定に、作れない指示を止めることを足すこと","by":["docs/adr/0256-follow-ocaml-printf-formats.md"],"kind":"supplement"}]

## 文脈

[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) は OCaml 標準ライブラリの大部分をソースから埋め込んだが、`Format` モジュールは `CamlinternalFormat` への依存を理由に対象外とした。
その後、別ブランチ（`ADR 0077` から `ADR 0079`）の実装後に実施された再検査（`ocaml-library-recheck-0077-0079.md`）により、構文エラーや `Map.Make` 停止が解消された結果、次の 3 つの残課題が最前面に現れた。

第一に、`camlworks/dream` と `mirage/ocaml-cohttp` が `Format.pp_print_string` および `Format.ksprintf` の未解決で停止する。
第二に、`ocsigen/lwt` の `lwt_dls.ml` が `ppx_optcomp` の `[@@if ocaml_version ...]` 属性により同名の `module Impl = struct ... end` を 2 つ並べてから `include Impl` を行うため、`Lwt_dls.self_token` が未解決になる。
第三に、残る 7 ライブラリが C スタブの `PrimitiveDecl` と `cppo` 未展開ファイルで停止しており、C スタブ除外リストの運用単位を明確にする必要がある。

この ADR は、`Format` モジュールの主要関数の下ろし、`ppx_optcomp` 属性による重複モジュール定義の扱い、および C スタブ除外マニフェストの運用境界を定める。

## 調査した事項

[languages/ocaml/src/lower.rs](../../languages/ocaml/src/lower.rs)、[languages/ocaml/src/stdlib.rs](../../languages/ocaml/src/stdlib.rs)、[languages/ocaml/grammar/OCaml.hpeg](../../languages/ocaml/grammar/OCaml.hpeg)、[languages/common/src/names.rs](../../languages/common/src/names.rs)、および再検査文書 `ocaml-library-recheck-0077-0079.md` を調べた。

### `Format` モジュールの状態

- `languages/ocaml/src/lower.rs:68` の `STDLIB_MODULES` には `"Format"` が含まれているため、`open Format` や `module F = Format` はエラーにならず読み飛ばされる。
- しかし `languages/ocaml/src/stdlib.rs:16-85` の `EMBEDDED` には `"CamlinternalFormatBasics"`（28 行）はあるが `"Format"` は無く、`languages/ocaml/lib/stdlib/format.ml` も存在しない。
- その結果、再検査では `camlworks/dream` が `logs-0.10.0/src/logs.ml:21:12` の `unresolved name Format.pp_print_string` で、`mirage/ocaml-cohttp` が `base64-3.5.2/src/base64.ml:90:22` の `unresolved name Format.ksprintf` で停止した。

### `ppx_optcomp` と重複モジュール定義の扱い

- `languages/ocaml/grammar/OCaml.hpeg:752` は `PostItemAttribute <- '[@@' ![@] Sp AttrId Payload RB` として `[@@if ...]` を構文解析する。
- `languages/ocaml/src/lower.rs:587-589` の `collect_module` は `nested_structs(&items)` が返す同名の入れ子モジュールをすべて `out.push` で登録する。
- `languages/common/src/names.rs:117-129` の `NameEnv::from_interfaces` は同じ `ModulePath` を持つ複数エントリを 1 つに統合し、`entry.names.extend(...)` 後に重複除去する。
- このため、`lwt_dls.ml` のように `[@@if ocaml_version < (5, 0, 0)]` と `[@@if ocaml_version >= (5, 0, 0)]` の 2 つの `module Impl` が並ぶと、両方の定義が混在または上書きされ、`include Impl` 後の `Lwt_dls.self_token` が解決できなくなる。

### C スタブ除外境界の運用状況

- `languages/ocaml/src/lower.rs:1152-1166` の `lower_input_extern` は `%` で始まる組み込みプリミティブだけをテーブルで下ろし、それ以外の C スタブ宣言は [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の `unsupported declaration PrimitiveDecl` として拒否する。
- 再検査では、`janestreet/base`（`md5_lib.ml:21:1`）、`mirage/irmin`（`bigstringaf.ml:19:1`）、`owlbarn/owl`（`unsigned.ml:9:1`）、`janestreet/core` と `janestreet/incremental`（`blocking_sync.ml:1:1`）の 5 ライブラリが C スタブの `PrimitiveDecl` で、`janestreet/bonsai` と `janestreet/hardcaml` の 2 ライブラリが `cppo` 未展開の `ppxlib-0.39.0/astlib/location.ml` で停止した。

## 実装すること

### `Format` モジュールの下ろしと境界

`Format` モジュールを `STDLIB_MODULES` の読み飛ばし任せにせず、実利用される関数を下ろせるようにする。

- `languages/ocaml/lib/stdlib/` に組み込み済みの `ocaml/ocaml` 5.5.2 の仕様に合わせ、`Format.pp_print_string`、`Format.pp_print_int`、`Format.pp_print_float`、`Format.pp_print_char`、`Format.pp_print_bool`、`Format.pp_print_newline`、`Format.pp_print_space`、`Format.pp_force_newline`、`Format.pp_print_list`、`Format.fprintf`、`Format.printf`、`Format.eprintf`、`Format.sprintf`、`Format.asprintf`、`Format.ksprintf`、`Format.kasprintf`、`Format.std_formatter`、`Format.err_formatter`、`Format.str_formatter`、および `Format.flush_str_formatter` を提供する。
- `CamlinternalFormat` 全体の GADT 解釈に依存する高機能フォーマット指令の完全再現は避け、`Printf` と同様の組み込み書式展開およびバッファ/ホスト出力下ろし（[ADR 0018](0018-host-effects-metering-and-embed-abi.md) 連携）として実装する。
- 静的フォーマット文字列リテラル以外の動的フォーマット引数や `Format.formatter` のカスタムコールバック生成（`make_formatter` 等）など未対応の関数は、呼び出し時に `unresolved name` または `unsupported` として明示的に失敗させる。

### `ppx_optcomp`（`[@@if ...]`）による条件付き項目の静的選択

`collect_interface`（`languages/ocaml/src/lower.rs:518`）および構造項目の下ろし（`lower_structure_item`、`lower.rs:1116`）の双方で、項目に付随する `PostItemAttribute` のうち `if`（`ppx_optcomp`）を共通ヘルパーで評価する。

- 埋め込み標準ライブラリと同じ版である OCaml `5.5.2`（`(5, 5, 2)`）を基準環境とし、`ocaml_version` に対する比較式（`<`、`<=`、`>`、`>=`、`=`、`<>`、および `&&` / `||` / `not`）を静的に評価する。
- 条件が偽と評価された `ModuleBinding`、`LetBindings`、`PrimitiveDecl`、`IncludeStmt` などの構造項目は、インタフェース収集と下ろしの両方から完全に除外する。
- これにより、`lwt_dls.ml` の 2 つの `module Impl` のうち現在の版に合致する片方だけが残り、`include Impl` と `Lwt_dls.self_token` が解決する。
- `ocaml_version` 以外の未知の変数を含む `[@@if ...]` 式、または評価できない属性式に遭遇した場合は黙って捨てず、未前処理ファイルとして明示的なエラーを返す。

### C スタブおよび未前処理ファイル除外リストの運用明確化

10 ライブラリの評価マニフェスト（`.lenient.files`）の運用規則を次のとおり固定する。

- 入力ファイルのトップレベルまたは入れ子モジュール内に `%` で始まらない `PrimitiveDecl` を 1 つ以上含むファイルは、C スタブ依存ファイルとして純粋 OCaml 評価マニフェストからファイル単位で除外し、除外理由を `.tsv` に記録する。
- すでに定めた `cppo` 未展開ファイル（`(*IF_AT_LEAST ...*)` を含むファイル）も同様にファイル単位で除外し、理由を記録する。
- 除外後に残った純粋 OCaml ファイル群（C スタブ呼び出し先を呼ぶため `unresolved name` となるファイルと、純粋 OCaml のみで完結するファイルを区別して記録）を再実行し、言語機能不足と外部 C 境界を混同しないようにする。

## 実装しないこと

- `CamlinternalFormat` による GADT ベースの全フォーマット記述子の完全な静的および動的展開。
- `ppx_optcomp` の `[%%import ...]` や任意ユーザー定義マクロを含むフルプリプロセッサの実装。
- C スタブ（`caml_*`、`integers_*` 等）の動的リンクや外部 C コンパイラ連携。

## 不変条件

- `I1`: `Format.pp_print_string` および `Format.ksprintf`（`Format.asprintf` を含む）が解決および下ろしでき、期待される文字列または出力を生成する。
- `I2`: `[@@if ocaml_version < (5, 0, 0)]` と `[@@if ocaml_version >= (5, 0, 0)]` を持つ同名の `module Impl` が並んだ入力では、`>= (5, 0, 0)` 側のみが有効になり、その後の `include Impl` で定義を参照できる。
- `I3`: `ocaml_version` 以外の未知の条件を含む `[@@if ...]` は黙って無視されずエラーを報告する。
- `I4`: `%` で始まらない C スタブの `PrimitiveDecl` は、配置位置に関わらず [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) に従い `unsupported declaration PrimitiveDecl` を報告する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Format.ksprintf (fun s -> s) "v=%d" 42` | `"v=42"` を返す | `I1` |
| `Format.pp_print_string Format.str_formatter "ok"; Format.flush_str_formatter ()` | `"ok"` を返す | `I1` |
| `module Impl = struct let x = 1 end [@@if ocaml_version < (5, 0, 0)]` と `module Impl = struct let x = 2 end [@@if ocaml_version >= (5, 0, 0)]` に続く `include Impl` | `x` が `2` を返す | `I2` |
| `let x = 1 [@@if unknown_flag]` | 未対応の条件付き属性エラーを返す | `I3` |
| `external c_fn : int -> int = "my_c_stub"` | `unsupported declaration PrimitiveDecl` を返す | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る（`I3` と `I4` のエラー検査を含む）。
- `A2`: `languages/common` と `languages/ocaml` の既存テストおよび `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: 選定済み 10 ライブラリについて、`camlworks/dream`（`logs.ml`）、`mirage/ocaml-cohttp`（`base64.ml`）、および `ocsigen/lwt`（`lwt_dls.ml`）の停止が解消することを確認し、あわせて C スタブ除外リストを適用した再検査結果を `docs/research/` に記録する。

## テスト設計

`languages/ocaml/tests/adr0089.rs` を作成し、`adr0089_i1_...` から `adr0089_i4_...` のテストを先に書いて失敗することを確認してから実装する。
`I1` のテストは `Format.ksprintf` や `Format.pp_print_string` を単体および複数ファイル経由で実行し、出力文字列を検証する。
`I2` のテストは同名の `module Impl` を `[@@if ocaml_version ...]` で分岐させたうえで `include Impl` する複数ファイルおよび単一ファイルのケースをネイティブと Wasm で検証する。
`I3` と `I4` はエラー文字列が期待どおりの診断を含むことを検証する。

## トレードオフ

`Format` を `CamlinternalFormat` のフル GADT 展開ではなく主要関数および書式展開の組み合わせとして実装する選択は、GADT や `Obj` の動的表現を完成させる前に実用ライブラリ（`logs`、`base64` 等）の停止を解消できる。
同様に、`ppx_optcomp` を `ocaml_version` 条件の静的評価に限定する選択は、汎用プリプロセッサを抱え込む複雑さを避けつつ `lwt_dls.ml` のようなバージョン分岐を正しく扱える。
C スタブ除外リストをファイル単位で記録する運用は、純粋 OCaml の言語機能不足と外部 C 実装の欠如を明確に切り分けられる一方、C スタブに依存する呼び出し元は除外後の未解決エラーとして別に記録する必要がある。

## 参考文献

- [ADR 0018: ホストの効果の計測と組み込み ABI](0018-host-effects-metering-and-embed-abi.md)
- [ADR 0051: 言語のフロントエンドで下ろせない宣言を報告する](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0064: OCaml の標準のライブラリを OCaml のソースから下ろし、`external` を mimoid の組み込みの演算に置き換え、局所の `open` を下ろす](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [languages/ocaml/src/lower.rs](../../languages/ocaml/src/lower.rs)
- [languages/ocaml/src/stdlib.rs](../../languages/ocaml/src/stdlib.rs)
- [languages/ocaml/grammar/OCaml.hpeg](../../languages/ocaml/grammar/OCaml.hpeg)
- [languages/common/src/names.rs](../../languages/common/src/names.rs)
