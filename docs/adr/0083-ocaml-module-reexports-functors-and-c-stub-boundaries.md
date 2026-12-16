# ADR 0083: OCaml の多段モジュール再輸出、ファンクタ展開、C スタブと前処理の境界を定める

Status: accepted

## 文脈

[ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md) は入れ子モジュールと単純なモジュール別名を導入し、[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) は組み込み標準ライブラリの `external` 下ろしを導入した。
しかし 10 ライブラリの検査をさらに進めると、三つの構造的な不足が連続して現れる。
第一に、`module A = B` や `include (M : S)` のように多段の別名やシグネチャ制約付きの別名および再輸出を辿るコードが未解決になる。
第二に、`lwt_storage.ml`（51 行目）の `Map.Make(Int)` のようにファンクタ定義とファンクタ適用を下ろせず、付随して `map.ml`（80 行目）のインラインレコード付き構築子も解決できない。
第三に、`janestreet_base`、`owlbarn_owl`、`janestreet_core`、`janestreet_incremental`、`janestreet_bonsai`、`janestreet_hardcaml` では、C スタブ宣言（`caml_obj_dup`、`integers_*`、`caml_blocking_*`）と `cppo` 前処理済みでないソース（`ppxlib/astlib`）で止まっており、言語機能として下ろすものと検査マニフェストから除外するものの境界を厳密に定める必要がある。

## 調査した事項

多段モジュール別名と `include (M : S)` について、`languages/ocaml/src/lower.rs` の `plain_module_path`（764 行目）、`resolve_interface_module`（631 行目）、`resolve_module_ref`（1467 行目）を調べた。
現行の `resolve_module_ref` は `find_nested_module` と 1 段の `NameKind::Module` 参照およびファイル先頭の `aliases` を辿るが、別名先がさらに別の `NameKind::Module` 別名である多段連鎖や、入れ子モジュール `A.B` の内部にある別名 `Alias` を指す `A.B.Alias.f` のような修飾連鎖を解決できない。
また `plain_module_path` は `ModuleBindingBody` 内に括弧とシグネチャ制約 `(M : S)` が付くと `None` を返すため、`include (M : S)` が無視される。

ファンクタについて、`stdlib/map.ml`（74 から 160 行目）と `ocsigen_lwt/src/core/lwt_storage.ml`（51 行目）を調べた。
`stdlib/map.ml` の `Make (Ord : OrderedType)` は内部で型、例外、値関数、さらにインラインレコード構築子 `Node of {l:'a t; v:key; d:'a; r:'a t; h:int}` を定義する。
このうち別のファイル（`lwt_storage.ml`）から `Map.Make(Int)` として適用されるケースでは、`collect_interface` 段階と複数ファイルコンパイル（`compile_library`）を跨いでファンクタ本体を参照できる設計が要る。

`PrimitiveDecl` と `cppo` の境界について、10 ライブラリのエラー個所を調べた。
`md5_lib.ml`（21 行目）の `caml_obj_dup`、`integers-0.8.0/src/unsigned.ml`（9 行目）の `integers_*`、`basement-git/src/blocking_sync.ml`（1 行目）の `caml_blocking_*` はいずれも `%` で始まらない C スタブである。
一方、入れ子の `module M = struct ... end`、ファンクタ本体、`let module M = struct ... end in ...` の内側に `%identity` などの `%` 組み込み `external` が置かれた場合は、[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の `I5` に沿って組み込み表で下ろすのが一貫している。
また `ppxlib-0.39.0/astlib/` の構文エラーを全マニフェスト（4,142 ファイル）で検索したところ、`IF_AT_LEAST` または `IF_NOT_AT_LEAST` を含む未前処理ファイルは `astlib.ml`、`longident.ml`、`location.ml`、`keyword.ml`、`longident_504.ml` の 5 ファイルのみであった。

## 実装すること

### 多段モジュール別名と `include (M : S)` の解決

`languages/ocaml/src/lower.rs` の `plain_module_path` で、括弧付きモジュール式とシグネチャ制約 `(M : S)` を剥がして内部のモジュール式パスを抽出できるようにする。
また `resolve_interface_module` と `resolve_module_ref` に循環防止用の訪問集合（または深さ上限）を付けた多段解決を導入し、`module A = B`、`module B = C.D`、入れ子内の別名 `X.Y.Alias.f`、`include Alias`、`include (M : S)` を元の定義モジュールとエクスポート表まで辿って解決する。
あわせて `OCaml.hpeg` のインラインレコード付きバリアント定義 `C of { ... }` のフィールドと構築およびパターン照合が通常レコードと整合して下ろせるようにする。

### ファンクタ定義と適用のコンパイル時展開

`module F (X : S) = struct ... end`（多引数の `module F (X : S1) (Y : S2) = ...` を含む）とファンクタ適用 `module M = F(X)`、`include F(X)`、`F(struct ... end).v` を下ろせるようにする。
`collect_interface` と `compile_program` および `compile_library` において、ファンクタの仮引数リスト、構文木（`ModuleStruct` 本体）、宣言時スコープの環境をモジュール単位の補助テーブルに保持し、適用側で実引数 `X`（パス指定または無名 `struct ... end`）へ束縛して本体をその適用先モジュール接頭辞のもとでインスタンス化して下ろす。
他言語のフロントエンドや共通 CLI 契約（`languages/common/src/cli.rs`）の公開型を破壊しないため、ファンクタ定義と実体の保持は `languages/ocaml` のコンパイル単位やインタフェース文脈内に閉じる。
シグネチャ束縛 `functor (X : S) -> ...` の型情報と破壊的置換 `with type ...` は消去して計算本体のみを展開する。

### 非トップレベルおよびファンクタ内 `%` external と C スタブおよび cppo の除外境界

[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の `I5` を非トップレベルとファンクタ内部へ拡張し、入れ子モジュール、`include struct ... end`、`let module ... in ...`、展開済みファンクタ本体の内側にある `%` 接頭辞の `external` 宣言は `externs.rs` の組み込み表で下ろす。
これに対し、入力ソース内にある `%` 接頭辞以外の `external`（`caml_*` や `integers_*` などの C スタブ）は、配置位置（トップレベルか入れ子か）に関わらず [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の `unsupported declaration \`PrimitiveDecl\`` を報告する。

10 ライブラリの選定済み検査マニフェスト（`.lenient.files`）の境界として、次の二種類は mimoid 言語仕様の欠落ではなく対象外ソースとして除外する基準を定める。

- C スタブを直接実装前提とするパッケージとファイル（`integers`、`basement`、`base_stubs`、`lwt/unix`、`digestif/c`、`caml_obj_dup` などの C FFI ラッパー）。
- コンパイル前に `cppo` 前処理を必要とする未展開の `(*IF_AT_LEAST ...*)` テンプレートファイル（`ppxlib-0.39.0/astlib/{astlib,longident,location,keyword,longident_504}.ml`）。

これらの除外対象を除いた純粋 OCaml ファイルで、モジュール解決、ファンクタ展開、下ろしが進むことを検証対象とする。

## 実装しないこと

- ファーストクラスモジュール（`(module M : S)` と `(val e)`）の動的な受け渡し。
- レキシカルでない高階ファンクタの再帰適用や `with module ...` による複雑な型レベルの同値検査（型制約は消去する）。
- C スタブライブラリの動的リンクや外部共有ライブラリ呼び出しの実装。
- `cppo` マクロ展開器のフロントエンド内蔵（[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の方針を引き継ぐ）。

## 不変条件

- `I1`: 多段モジュール別名（`module A = B; module B = C`、入れ子内の `X.Y.Alias.f`）と `include (M : S)` が定義元の値、構築子、サブモジュールへ正しく解決する。
- `I2`: 同一ファイル内および別ファイルのファンクタ `F(X)`（多引数、`include F(X)`、無名 `struct ... end` 引数を含む）が適用先の型、値、インラインレコード構築子まで下ろせて実行できる。
- `I3`: 標準ライブラリの `Map.Make(Int)` のような実在ファンクタを別ファイルから適用し、`empty`、`add`、`find_opt` を実行できる。
- `I4`: 入れ子モジュール、`let module`、展開済みファンクタ内の `%` `external` は組み込み表で下ろせ、`%` で始まらない C スタブ `external` は引き続き `unsupported declaration \`PrimitiveDecl\`` を報告する。
- `I5`: C スタブ宣言を含まず、`cppo` 未処理でもない純粋 OCaml の複数モジュール群で、モジュール別名とファンクタにより前段の参照が途切れない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `module Orig = struct let v = 7 end; module M1 = Orig; module M2 = M1; include (M2 : sig val v : int end)` | `v` が `7` を返す | `I1` |
| `module Wrap = struct module Inner = Orig end; module Ref = Wrap.Inner` に対する `Ref.v` | `7` | `I1` |
| `module Make(X : sig val base : int end) = struct let add y = X.base + y end` に対する `module A = Make(struct let base = 10 end)` と `include Make(...)` | `A.add 5` が `15` | `I2` |
| 別ファイルの `Map.Make(Int)` を用いた `add 1 "a"` と `find_opt 1` | `Some "a"` | `I3` |
| 入れ子モジュールおよびファンクタ内の `external id : 'a -> 'a = "%identity"` と `external stub : int -> int = "my_c_stub"` | `%identity` は実行成功、`my_c_stub` は `unsupported declaration PrimitiveDecl` | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る（`my_c_stub` 行のエラー検査を含む）。
- `A2`: `common` と `ocaml` の既存テストおよび `cargo clippy --all-targets -- -D warnings` がエラー無く通る。
- `A3`: 選定済み 10 ライブラリの `.lenient.files` を再実行し、純粋 OCaml 部分におけるモジュール別名未解決（`janestreet_base` の前段や同類箇所）および `ocsigen_lwt` の `Map.Make` 停止が解消することと、残る `PrimitiveDecl` / `cppo` 停止が定めた除外境界に一致することを記録する。

## テスト設計

`languages/ocaml/tests/adr0083.rs` を作成し、`adr0083_i1_...` から `adr0083_i4_...` のテストを先に書いて失敗することを確認してから実装する。
複数ファイル越しファンクタのテスト（`I3`）は `compile_library` 経路（複数入力ファイル）を用いて、`Map.Make(Int)` やユーザー定義ファンクタの別ファイル適用をネイティブと Wasm で検証する。
`I4` の `unsupported declaration` 検査はエラー文字列が `PrimitiveDecl` を含むことを検証する。

## トレードオフ

ファンクタ本体を CST（または展開用メタデータ）のまま保持して適用箇所ごとに具象展開する方式は、MCore や全言語共通 IR（`FrontendExpr`）に高階モジュール概念を持ち込まずに済む。
そのため他の言語フロントエンドやランタイムに影響を与えず、`Map.Make` や `Set.Make`、`Hashtbl.Make` のような実用上大半を占めるファンクタパターンを迅速に支えられる。
代わりに、ファンクタの動的生成（ファーストクラスモジュール）は扱えないが、これは実装しないこととして線引きを明確にする。

## 参考文献

- [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [languages/ocaml/lib/stdlib/map.ml](../../languages/ocaml/lib/stdlib/map.ml)
- [languages/ocaml/src/lower.rs](../../languages/ocaml/src/lower.rs)
- [languages/common/src/cli.rs](../../languages/common/src/cli.rs)
