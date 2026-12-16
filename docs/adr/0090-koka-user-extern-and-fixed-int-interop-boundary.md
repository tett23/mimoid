# ADR 0090: Koka のユーザー定義 `extern` 境界、`cctx` と固定幅整数比較、および高階引数推論の残課題

Status: accepted

## 文脈

Koka フロントエンドでは、[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)、[ADR 0061](0061-koka-type-directed-overloads-and-implicit-parameters.md)、[ADR 0065](0065-koka-int-finally-and-float-show-match-koka.md)（および別ブランチの `ADR 0066` と `ADR 0074` から `ADR 0078` が扱う型エイリアス、短縮モジュール見出し、名前付き引数、暗黙ブロック閉じ、構築子判定関数）によって多くの標準ライブラリおよび構文課題が整理された。
しかし、[Koka の標準ライブラリと多重定義の実装後のライブラリ検査](../research/koka-stdlib-and-overload-library-recheck.md)および先行調査が示した課題のうち、次の 4 点がまだ ADR 化されていない。

第一に、ユーザーライブラリが独自に定義する `extern` 宣言（先行調査で 9 ライブラリに 314 行存在）の扱いと評価マニフェスト上の境界である。
第二に、`std/core/types` が定義する構成文脈 `cctx<a,b>` と `cctx/(++.)` の組み込み下ろしである。
第三に、`ssize_t` などの非タグ化 64 ビット整数型に対する比較演算子の網羅と `ExactInt` フォールバック防止である。
第四に、`core-components.kk` や `reactives.kk`、および `cladam/klap` や `koka-community/std` で残る高階関数値引数と無名関数遅延検査の型推論順序である。

この ADR は、上記 4 点の境界と実装仕様を定める。

## 調査した事項

[languages/koka/src/lower.rs](../../languages/koka/src/lower.rs)、[languages/koka/src/externs.rs](../../languages/koka/src/externs.rs)、[languages/koka/src/exact.rs](../../languages/koka/src/exact.rs)、[languages/koka/src/typeck.rs](../../languages/koka/src/typeck.rs)、[languages/koka/lib/std/core/types.kk](../../languages/koka/lib/std/core/types.kk)、および [Koka の標準ライブラリと多重定義の実装後のライブラリ検査](../research/koka-stdlib-and-overload-library-recheck.md) を調べた。

### ユーザー定義 `extern` の現状

- `languages/koka/src/lower.rs:844-846` は、入力ファイルのトップレベル宣言について `"PureDecl" | "AliasDecl" | "TypeDecl" | "EffectDecl"` 以外（すなわち `ExternDecl`）を `unsupported_declaration(decl)` として拒否する（[ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) `I6`）。
- 一方、[同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)（43 行）が示すとおり、選んだライブラリ自身にも C、C#、JavaScript を名指す `extern` が 314 行含まれる。

### `cctx` と固定幅整数比較の現状

- `languages/koka/lib/std/core/types.kk:512-558` は `abstract value type cctx<a,b>` と `cctx/(++.)`、`cctx/(++)`、`cctx/empty`、`@cctx-create`、`@cctx-extend` などの C/JS インライン `extern` を定義するが、`languages/koka/src/externs.rs`（947 から 996 行付近）にはこれらが登録されていない。
- `languages/koka/src/exact.rs:9-10` では `int64`、`int32`、`ssize_t`、`char` は非タグ化 64 ビット整数として扱われる。
- しかし `languages/koka/src/externs.rs:1211-1220` の `std/core/vector/ssize_t` には `(<=)`、`(>=)`、`(<)` はあるが `(==)`、`(!=)`、`(>)` が無い（`std/num/int64` と `std/num/int32` は 1263 から 1268 行に 6 種の比較を持つ）。
- さらに `languages/koka/src/lower.rs:1895-1918` の `combine_op` は、`self.plans` に `Plan::Call` が無い二項演算子を `int_op`（`std/core/int` の `ExactInt` 演算）へフォールバックさせるため、型解決が外れた固定幅整数比較が誤って `ExactInt` 演算に落ちる危険がある。

### 高階関数値引数と無名関数遅延検査の残課題

- [Koka の標準ライブラリと多重定義の実装後のライブラリ検査](../research/koka-stdlib-and-overload-library-recheck.md)（30、36、57 から 58 行）のとおり、`cladam/klap` の `remaining.map(string)` では `languages/koka/src/typeck.rs:2136` が `string` を `map` 選定前に即座に解決しようとして `ambiguous name string` になる。
- また `koka-community/std` の `with-c-string(s, fn(p) ...)` では `languages/koka/src/typeck.rs:1895-1901` が無名関数引数を遅延検査するため、本体の制約が候補選定前に効かず `ptr/with-c-string` と `cptr/with-c-string` の両方に合致して曖昧になる。
- `koka-community/html`（`html/core-components.kk:22:3`）と `koka-community/reactives`（`reactives/reactives.kk:399:62`）は型エイリアス展開と名前付き引数の後続でも上記と類似の型推論と `extern` 境界の影響を受ける（同 34 から 35、59 から 60 行）。

## 実装すること

### ユーザー定義 `extern` 境界の明確化

ユーザーライブラリおよびその依存ソースに含まれる `ExternDecl` は、引き続き [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) および [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md) `I6` に従い `unsupported declaration ExternDecl` を返す境界を維持する。
ライブラリの再検査マニフェスト上では、これら外部 C/JS/C# 実装を直接持つファイルを外部言語境界として区別して記録し、言語機能不足と混同しない。

### `cctx` と `ssize_t` 比較演算子の組み込みサポート

`languages/koka/src/externs.rs` に以下の組み込み下ろしを追加し、標準ライブラリ `std/core/types` と `std/core/vector` の整合性を保つ。

- `std/core/types` の `cctx` 関連 `extern`（`cctx/empty`、`@cctx-create`、`@cctx-extend`、`@cctx-compose-extend`、`cctx/(++.)`、`cctx/(++)`）を、実行時の破壊的再利用を行わない純粋な構成適用関数（クロージャまたは部分適用チェーンの合成と適用）として組み込み表に追加する。
- `std/core/vector/ssize_t/(==)`、`std/core/vector/ssize_t/(!=)`、`std/core/vector/ssize_t/(>)` を `std/num/int64` や `std/num/int32` と同じ `PrimOp::Eq`、`PrimOp::Ne`、`PrimOp::Gt` として `externs.rs` に追加する。
- `languages/koka/src/lower.rs` の `combine_op`（1887 行）において、被演算子の型が非タグ化固定幅整数（`int64`、`int32`、`ssize_t`）と判明しているにもかかわらず `Plan::Call` が選択されなかった場合は、`ExactInt` 用の `int_op` へ黙ってフォールバックせず型検査または下ろしエラーとして検知する。

### 高階関数値引数と無名関数遅延検査の解決順序改善

`languages/koka/src/typeck.rs` の引数検査と多重定義選択の順序を改め、`cladam/klap`、`koka-community/std`、`core-components.kk`、および `reactives.kk` の後続課題に対応する。

- 関数呼び出しの実引数に無名関数（`Lambda` / `Block`）または複数のオーバーロード候補を持つ識別子（`Found::Funcs`）が含まれる場合、単一候補であれば呼び出し先の期待型を伝播して単一化し、呼び出し先自体にも複数の候補がある場合は、実引数側の確定可能な型情報と本体側の最小限の制約（未決のままにせず各候補との試行単一化）を用いて候補を絞り込む。
- 特に `map(string)` のように高階関数へ渡される多相または多重定義の関数値引数は、`arg_expr` 時点で即時解決して曖昧エラーにせず、呼び出し先候補（`map`）の仮引数型（例：`a -> b`）で期待型を制約した後に候補を確定する。

## 実装しないこと

- ユーザーライブラリが定義する C、C#、JavaScript `extern` の実行時リンクおよび FFI 実装。
- `cctx` に対する FIP（Functional In-Place）のインプレース書き換え最適化（意味的等価な純粋構成として下ろす）。
- `lib/std/time/ut1.kk` のような構文未対応除外ファイルの取り込み。

## 不変条件

- `I1`: 入力ファイル（`std/` 以外のユーザーコード）の `ExternDecl` は常に [ADR 0051](0051-report-unsupported-declarations-in-language-frontends.md) の `unsupported declaration` を報告する。
- `I2`: `std/core/types` の `cctx` および `cctx/(++.)` を用いたプログラム（例：リスト構成や末尾追加）がコンパイルおよび実行でき、標準 Koka と同じ結果を返す。
- `I3`: `ssize_t`、`int64`、`int32` の 6 種の比較演算子（`==`、`!=`、`<`、`<=`、`>`、`>=`）がすべて非タグ化 64 ビット整数の比較として下ろされ、`ExactInt` の `int_op` に誤フォールバックしない。
- `I4`: `remaining.map(string)` のような多重定義された関数値引数と、`with-c-string(s, fn(p) ...)` のような無名関数引数を持つ多重定義呼び出しが、呼び出し先と引数の型制約を合わせて一意に解決する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| ユーザー定義 `extern foo() : int { c "my_foo" }` | `unsupported declaration ExternDecl` を返す | `I1` |
| `cctx` を用いた値構成と `c ++. x` | 構成された正しい値を返す | `I2` |
| `1.ssize_t == 1.ssize_t` および `2.ssize_t > 1.ssize_t` | `True` を返す | `I3` |
| `int64` / `int32` / `ssize_t` 比較で `Plan::Call` が欠落した場合 | 黙って `ExactInt` 演算に落とさずエラーを報告する | `I3` |
| `[1, 2].map(string)` | `["1", "2"]` を返す | `I4` |
| オーバーロードされた関数へ `fn(p) ...` を渡す呼び出し | 本体の制約により正しい候補を 1 つ選ぶ | `I4` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る（`I1` と `I3` のエラー検査を含む）。
- `A2`: `languages/common` と `languages/koka` の既存テストおよび `cargo clippy --all-targets -- -D warnings` が通る。
- `A3`: 選定済み 10 ライブラリを再実行し、`cladam/klap`、`koka-community/std`、`koka-community/html`（`core-components.kk`）、および `koka-community/reactives`（`reactives.kk`）における上記エラーの解消と、ユーザー定義 `extern` 境界での停止状況を `docs/research/` に記録する。

## テスト設計

`languages/koka/tests/adr0090.rs` を作成し、`adr0090_i1_...` から `adr0090_i4_...` のテストを先に書いて失敗することを確認してから実装する。
`I2` と `I3` は実際に値を計算して出力するプログラムをネイティブと Wasm の両方で実行して検証する。
`I4` は `std/core` を含むプログラムで `map(string)` と無名関数付き多重定義呼び出しを実行して検証する。
`I1` はエラー文字列が `ExternDecl` を含むことを検証する。

## トレードオフ

ユーザー定義 `extern` を受け入れずエラー境界に留める方針は、C/JS/C# の FFI ランタイムを mimoid に持ち込まずに済むためコンパイラの単純さを保てる。
`cctx` をインプレース書き換えではなく純粋な構成関数として下ろす方針は、ヒープ上のフィールドポインタ操作を要しないため安全に実装できるが、FIP 特有のゼロアロケーション性能は得られない。
高階関数値引数と無名関数引数の型推論で呼び出し先候補ごとの試行単一化を行う設計は、多重定義の解決精度を大きく高める一方、候補数が多い場合に型検査の探索コストがわずかに増える。

## 参考文献

- [Koka の標準ライブラリと多重定義の実装後のライブラリ検査](../research/koka-stdlib-and-overload-library-recheck.md)
- [同じ言語の依存のソースと一緒にコンパイルする基準での、ライブラリのコンパイル検査](../research/library-compilation-trial-with-same-language-dependencies.md)
- [ADR 0051: 言語のフロントエンドで下ろせない宣言を報告する](0051-report-unsupported-declarations-in-language-frontends.md)
- [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](0058-koka-standard-library-from-source-and-top-level-values.md)
- [ADR 0061: Koka のフロントエンドで、型の検査により多重定義と暗黙の引数を選ぶ](0061-koka-type-directed-overloads-and-implicit-parameters.md)
- [ADR 0065: Koka の `int`、`finally`、浮動小数点数の `show` を Koka の意味に合わせる](0065-koka-int-finally-and-float-show-match-koka.md)
- [languages/koka/src/lower.rs](../../languages/koka/src/lower.rs)
- [languages/koka/src/externs.rs](../../languages/koka/src/externs.rs)
- [languages/koka/src/exact.rs](../../languages/koka/src/exact.rs)
- [languages/koka/src/typeck.rs](../../languages/koka/src/typeck.rs)
- [languages/koka/lib/std/core/types.kk](../../languages/koka/lib/std/core/types.kk)
