# ADR 0107: OCaml の `PrimitiveDecl` と Koka の `ExternDecl` の組込マップおよび安全スタブによる遅延エラー下ろし

Status: superseded [{"part":"不変条件 I3 の手段のうち、実装の無い宣言の呼び出しが `FrontendExpr::Throw` で例外を投げる部分","by":["docs/adr/0259-stop-on-unsupported-externals.md"],"kind":"replace"}]

## 文脈

[6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)において、各言語の標準ライブラリ全ファイルを `--emit obj` で単体コンパイルした結果、OCaml は `19/60`、Koka は `13/64` の通過にとどまった。失敗の最大要因は、OCaml の `PrimitiveDecl` 未対応（28 件）と組込 `external` 欠如（10 件）、および Koka の `ExternDecl` 未対応（28 件）である。

現行のフロントエンドは、埋め込み標準ライブラリを `compile_library` 経由で下ろす場合には組込テーブル（`externs::lookup`）を参照する一方、標準ライブラリファイルを単体入力として下ろす場合や未登録の外部宣言を呼ぶ場合にはコンパイル時エラーで停止する。この挙動は、未使用の外部宣言を 1 つ含むだけの標準ライブラリファイルやユーザーコードのコンパイルを阻害している。

この ADR は、OCaml の `PrimitiveDecl`（`%*` および `caml_*`）と Koka の `ExternDecl` について、既存の組込テーブルへのマップと、未実装外部宣言の安全スタブ（呼出時のみトラップまたは構造化エラーを送出し、未使用ならモジュールを通過させる遅延エラー）による下ろし仕様を定める。これにより、[ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md)、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)（`I3`、`I6`）、[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)（`I3`、`I5`）、[ADR 0089](0089-ocaml-format-stdlib-and-optcomp-boundary.md)（`I4`）、および [ADR 0090](0090-koka-user-extern-and-fixed-int-interop-boundary.md)（`I1`）が定めていたコンパイル時拒否の境界を更新する。

## 調査した事項

[languages/ocaml/src/lower.rs](../../languages/ocaml/src/lower.rs)、[languages/ocaml/src/externs.rs](../../languages/ocaml/src/externs.rs)、[languages/koka/src/lower.rs](../../languages/koka/src/lower.rs)、[languages/koka/src/externs.rs](../../languages/koka/src/externs.rs)、[languages/koka/grammar/Koka.hpeg](../../languages/koka/grammar/Koka.hpeg)、[languages/common/src/ir.rs](../../languages/common/src/ir.rs)、および [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)を調べた。

### OCaml の `PrimitiveDecl` 下ろし経路

OCaml フロントエンドでは、`lower_structure_item`（`languages/ocaml/src/lower.rs:2195`）が `"PrimitiveDecl"` を `lower_input_extern`（`languages/ocaml/src/lower.rs:2208-2222`）へ渡す。`lower_input_extern` は `primitive_decl(pd)`（`languages/ocaml/src/lower.rs:184-200`）で `ExternInfo { prim, arity, ret_float }` を取得した後、`!info.prim.starts_with('%')` の場合に `Err(unsupported_declaration(pd))` を返す（2212-2214 行）。

そのため、`caml_*` プリミティブは `languages/ocaml/src/externs.rs` に実装済みであっても単体入力ファイルでは宣言時点で拒否され、`array.ml`、`bytes.ml`、`char.ml`、`int.ml`、`string.ml`、`stdlib.ml` など 28 件が停止する。さらに、`%` で始まるプリミティブでも `externs::lookup` に無いものは関数を生成せず、呼出側の `check_extern`（`languages/ocaml/src/lower.rs:2248-2256`）が `Err(unsupported_external(node, &info.prim))` を返すため、`atomic.ml` や `hashtbl.ml` など 10 件が停止する。ライブラリ経路の `lower_library_extern`（`languages/ocaml/src/lower.rs:2226-2237`）も `externs::lookup` に無い場合に `Err(unsupported_external(pd, &info.prim))` で即座に失敗する。

### Koka の `ExternDecl` 下ろし経路

Koka フロントエンドでは、`lower_program`（`languages/koka/src/lower.rs:984-1027`）がトップレベル宣言を `"PureDecl" | "AliasDecl" | "TypeDecl" | "EffectDecl"` に限定し、それ以外を `Err(unsupported_declaration(decl))` とする（995-998 行）。`top_defs` ループ（1000-1008 行）でも `DefKind::Extern(_)` は空アームで読み飛ばされるため、`core.kk`、`core/int.kk`、`core/string.kk`、`num/int32.kk`、`os/file.kk` など `extern` または `extern import` を含む 28 件が宣言時点で停止する。

なお、文法上 `ExternDecl`（`languages/koka/grammar/Koka.hpeg:242-244`）は関数宣言形の `extern name(...)` と外部ファイル参照形の `extern import` / `extern include` の双方を含む。`top_defs`（`languages/koka/src/lower.rs:3600-3613`）は `QIdentifier` を持つ関数宣言形だけを `DefKind::Extern` として収集する。ライブラリ経路の `lower_def`（`languages/koka/src/lower.rs:1088-1131`）は `externs::lookup(&full)` が `None` の場合に `Err(unsupported_extern(ed, &d.raw))` を返し、`check_extern`（`languages/koka/src/lower.rs:1271-1284`）も `!externs::is_tabled(full)` でコンパイル時エラーを返す。

### `mimoid` IR の実行時エラー送出機構

`languages/common/src/ir.rs:348-350` の `throw_expr` は `FrontendExpr::Throw(Box::new(val))` を構築する。`languages/koka/src/externs.rs:1367-1373` では、実行時に到達してはならない `std/core/hnd/yield-extend` 等の組込関数に対し、`throw_expr(str_lit("std/core/hnd: yielding is not supported"))` を本体とする関数を生成するパターンがすでに使われている。`languages/ocaml/src/externs.rs:14,52,1674` でも同様に `throw_expr` を用いて例外やエラーを送出している。

## 実装すること

### 1. OCaml `PrimitiveDecl` の統一マップとスタブ生成

`lower_input_extern`（`languages/ocaml/src/lower.rs:2208`）における `!info.prim.starts_with('%')` の早期拒否を撤廃し、`lower_input_extern` と `lower_library_extern` の外部宣言下ろしを共通化する。宣言の `info.prim`（`%*` および `caml_*` の双方）で `externs::lookup(&info.prim)` を引き、一致するビルダーがあれば `extern_fn` により `FrontendFunc` を生成し、`self.fn_ret_float` に `info.ret_float` を記録する。

`externs::lookup(&info.prim)` が `None` を返す未実装プリミティブについては、コンパイル時エラーを返さず、安全スタブ関数を生成する。スタブ関数は `info.arity` 個の仮引数を持ち、本体として `throw_expr(str_lit(format!("unsupported external `{}`", info.prim)))` を返す `FrontendFunc` として出力する。あわせて `check_extern`（`languages/ocaml/src/lower.rs:2248-2256`）から `!externs::is_tabled(&info.prim)` によるコンパイル時拒否を除き、`info.ret_float` の参照のみを残す。

### 2. Koka `ExternDecl` の統一マップとスタブ生成

`lower_program`（`languages/koka/src/lower.rs:995-998`）の許可リストに `"ExternDecl"` を追加する。これにより `extern import` / `extern include` はコードを生成しない宣言として通過し、関数宣言形の `DefKind::Extern(ed)` は `top_defs` ループ内で `lower_def` と共通の `lower_extern_def` ヘルパーへ渡して下ろす。

`lower_extern_def` は修飾名 `full`（`<module>/<key>`）で `externs::lookup(&full)` を引き、存在する場合は `cctx_helpers` の出力および `exact::untag` / `exact::tag` 変換を含めて既存どおり `FrontendFunc` を生成する。`externs::lookup(&full)` が `None` の場合は、宣言されたアリティ `extern_arity(ed)` と `ret_type` を持つ安全スタブ関数を生成し、本体に `throw_expr(str_lit(format!("unsupported extern `{full}`")))` を配置する。あわせて `check_extern`（`languages/koka/src/lower.rs:1271-1284`）から `!externs::is_tabled(full)` によるコンパイル時エラーを除去する（`main` 不在時の effectful `val` 検査は維持する）。

### 3. 既存ランタイム/組込マップの再利用と境界テストの更新

OCaml と Koka の両方で、既存の `externs.rs` テーブルに登録済みの関数（OCaml の `caml_int_of_string`、`caml_array_make`、`caml_string_equal` 等、および Koka の `std/core/int/*`、`std/num/int32/*`、`std/num/float64/*` 等）はそのまま再利用し、標準ライブラリ単体コンパイル時にも組込実装へマップされるようにする。既存の単体テストのうち、未実装 `PrimitiveDecl` / `ExternDecl` のコンパイル時失敗を検証していたテスト（`adr0051_i1_external_is_reported`、`adr0051_i1_extern_is_reported`、`adr0058_i3_*`、`adr0064_i3_*`、`adr0064_i5_*`、`adr0089_i4_*`、`adr0090_i1_*`）は、本 ADR の遅延エラー化仕様に合わせて更新する。

## 実装しないこと

- すべての未実装 C ランタイム関数（`atomic_*`、`caml_obj_*`、`std/os/file` の OS システムコール、`float64-to-bits` 等）の個別ネイティブ実装。これらは後の ADR で必要に応じ `externs.rs` へ追加する。
- 外部 C オブジェクトや動的ライブラリ（`.so` / `.dylib`）の FFI リンク。
- `FrontendExpr::Throw` に代わる専用の `FrontendExpr` バリアントの新設（既存の `Throw` によるトラップ/構造化エラー送出を用いる）。
- OCaml の名前解決エラー（3 件）および Koka のオーバーロード解決・`val` 制約・名前解決エラー（23 件）の修正。

## 型とデータ構造

OCaml および Koka の中間表現（`FrontendFunc`、`FrontendExpr::Throw`）自体には型変更を加えない。両フロントエンドのローワリング層に設ける未実装外部宣言スタブ生成ヘルパーの入出力仕様を以下に示す。

```rust
/// 既存の `externs::lookup` が一致しない外部宣言に対して生成する遅延エラー関数仕様
/// - OCaml: `sym = self.top_sym(&name)`, `arity = info.arity`, `ret_float = info.ret_float`
/// - Koka:  `sym = d.sym`, `arity = extern_arity(ed)`, `ret_type` は `ExternType` に準拠
fn stub_extern_func(
    fresh: &mut Fresh,
    sym: &str,
    arity: usize,
    tag: &str, // 例: "unsupported external `caml_foo`" / "unsupported extern `main/foo`"
) -> FrontendFunc {
    let params = (0..arity).map(|i| fresh.fresh(&format!("_stub{i}"))).collect();
    let body = throw_expr(str_lit(tag));
    simple_fn(sym, true, params, body)
}
```

## 不変条件

- `I1`: `externs::lookup` に登録済みの `PrimitiveDecl`（`%*` と `caml_*` の双方）および `ExternDecl` は、ライブラリ経由・単体入力経由を問わず、対応する組込実装 `FrontendFunc` へローワリングされる。
- `I2`: `externs::lookup` に未登録の `PrimitiveDecl` または `ExternDecl` を含むモジュールは、当該関数が実行時に呼び出されない限り、`--emit obj` および `--emit mcor` のコンパイルに成功し、同一モジュール内の他の関数も正常に実行できる。
- `I3`: `externs::lookup` に未登録の `PrimitiveDecl` または `ExternDecl` が実行時に呼び出された場合、未定義動作やコンパイル時クラッシュを起こさず、識別可能なメッセージを含む実行時エラー（`FrontendExpr::Throw` によるトラップ/構造化エラー）を送出して停止する。
- `I4`: Koka の `extern import` / `extern include` 宣言はコードを生成しない宣言として扱われ、同一モジュール内の他の宣言の下ろしを妨げない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| OCaml 単体入力に `external f : string -> int = "caml_int_of_string"` を定義し `f "42"` を実行 | コンパイル成功し、`42` を返す | `I1` |
| Koka 単体入力（`module std/core/int`）または通常入力に既存マップ対象の `extern` を含み実行 | コンパイル成功し、組込実装の結果を返す | `I1` |
| OCaml 入力に未実装 `external g : int -> int = "caml_unknown_stub"` を定義し、別の関数 `h 1` のみ実行 | コンパイル成功し、`h 1` の結果を返す | `I2` |
| Koka 入力に未実装 `extern g(x : int) : int { c "my_stub" }` を定義し、`main` で `println(1)` のみ実行 | コンパイル成功し、`1` を出力する | `I2` |
| OCaml 入力で未実装 `external g : int -> int = "caml_unknown_stub"` を `g 1` として実行 | コンパイル成功し、実行時に `unsupported external \`caml_unknown_stub\`` で停止する | `I3` |
| Koka 入力で未実装 `extern g(x : int) : int { c "my_stub" }` を `g(1)` として実行 | コンパイル成功し、実行時に `unsupported extern` で停止する | `I3` |
| Koka 入力に `extern import { c file "x.h" }` と `fun main() { println(1) }` を並べる | コンパイル成功し、`1` を出力する | `I4` |

## 受けいれ条件

- `A1`: 不変条件の境界表に示したすべてのケースが、Wasm およびネイティブ（`--emit obj`）の両バックエンドで期待どおりに通過または実行時エラーで停止する。
- `A2`: `languages/ocaml` および `languages/koka` の全テストと `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md) の再現コマンドで OCaml（60 ファイル）と Koka（64 ファイル）の単体 `--emit obj` コンパイルを再計測し、`PrimitiveDecl` 起因（28 件）および `ExternDecl` 起因（28 件）の失敗が解消された通過数を記録する。

## テスト設計

- `adr0107_i1_ocaml_caml_primitive_uses_tabled_impl`: OCaml 単体入力の `caml_int_of_string` 宣言と実行が `42` を返すことを検証する（`I1`）。
- `adr0107_i2_unused_unimplemented_external_compiles_and_runs`: OCaml および Koka で未実装外部宣言を含むモジュールがコンパイルを通過し、他の関数が正常終了することを検証する（`I2`）。
- `adr0107_i3_called_unimplemented_external_traps_with_message`: OCaml および Koka で未実装外部宣言を呼び出した際、実行時に非ゼロ終了（トラップ/構造化エラー）し、エラーメッセージにプリミティブ名/extern 名が含まれることを検証する（`I3`）。
- `adr0107_i4_koka_extern_import_is_ignored_as_metadata`: Koka 入力の `extern import` 宣言がコンパイルエラーにならず、`main` が正常実行されることを検証する（`I4`）。

## トレードオフ

未実装の外部宣言をコンパイル時に拒否せず実行時スタブへ遅延することで、標準ライブラリおよび外部依存を持つモジュールのコンパイル通過率を大幅に向上させられる一方、本来サポートされていない FFI 関数への呼び出しエラーの検出がコンパイル時から実行時へ移る。しかし、標準ライブラリの多くは環境依存や補助的な `external` / `extern` を含むだけで主要 API は純粋な実装や組込マップで完結しており、未使用コードのためにモジュール全体を拒否するコストのほうが大きい。本設計は、スタブ関数に元の外部宣言名を埋め込んだ `FrontendExpr::Throw` を用いることで、誤って未実装経路を実行した場合でも原因箇所を即座に特定できるため、開発体験と網羅性のバランスに優れる。

## 参考文献

- `[P1]` [6 言語と Emet の標準ライブラリコンパイル調査](../research/2026-12-17-six-languages-and-emet-stdlib-survey.md)（2026-12-17）。
- `[P2]` [ADR 0051: 言語のフロントエンドで、下ろせない宣言を黙って捨てずにエラーにする](0051-report-unsupported-declarations-in-language-frontends.md)。
- `[P3]` [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](0058-koka-standard-library-from-source-and-top-level-values.md)。
- `[P4]` [ADR 0064: OCaml の標準のライブラリを OCaml のソースから下ろし、`external` を mimoid の組み込みの演算に置き換え、局所の `open` を下ろす](0064-ocaml-standard-library-from-source-and-local-opens.md)。
- `[P5]` [ADR 0089: OCaml の `Format` モジュール、`ppx_optcomp` 重複モジュール境界、および C スタブ除外運用](0089-ocaml-format-stdlib-and-optcomp-boundary.md)。
- `[P6]` [ADR 0090: Koka のユーザー定義 `extern` 境界、`cctx` と固定幅整数比較、および高階引数推論の残課題](0090-koka-user-extern-and-fixed-int-interop-boundary.md)。
