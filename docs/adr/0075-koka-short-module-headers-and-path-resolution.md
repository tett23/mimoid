# ADR 0075: Koka の短縮 `module` ヘッダとパッケージ相対の `import` 解決

Status: accepted

## 文脈

Koka のプログラムでは、ファイルの物理パスよりも短い末尾だけの `module` 宣言を書くことが認められている。
たとえば `HeikoRibberink/koka-hlib` の `hlib/ext/bytes.kk`（1 行）は `module bytes` を宣言し、`hlib/ds/bytesb.kk`（9 行）は `import hlib/ext/bytes` でそれを読み込む。
同様に `hlib/ds/indexed.kk`（1 行）は `module indexed` を、同じ階層の `hlib/ds/matrix.kk`（3 行）は `import hlib/ds/indexed` を書く。
さらに `HeikoRibberink/koka-ui` のように依存パッケージを同梱する場合、`koka-hlib` 側の `hlib/ext/list.kk`（1 行）と `koka-ui` 側の `components/list.kk`（1 行）がどちらも `module list` を宣言する。
`koka-ui` 側の `components/padding.kk`（3 行）は親ディレクトリにある `ui.kk` を `pub import ui` で再公開し、`canvas.kk`（6 行）や `components/list.kk`（3 行）は同じパッケージの `rect.kk`（`module rect`）を読み込む。

しかし現在の mimoid の Koka フロントエンド（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)）では、`module_path` がヘッダに書かれた名前だけ（またはファイル名だけ）を返す。
そのため `hlib/ext/bytes.kk` は `bytes` として登録され、`import hlib/ext/bytes` が ``unknown module `hlib/ext/bytes` `` で止まる。
さらに同じ `module list` を宣言した `hlib/ext/list.kk` と `components/list.kk` が `NameEnv` の同じキーに上書きされ、どちらか一方の公開名が消える。

この ADR では、ファイルパスと `module` ヘッダから一意な正規モジュールパスを決め、`import` と `pub import` がパッケージ内のディレクトリ距離を基準に最寄りの一致モジュールを解決する規則を定める。

## 調査した事項

`tett23/mimoid`（`00dd072`）の Koka フロントエンドと共通のモジュール環境を調べた。
`languages/koka/src/lower.rs`（105-117 行）の `module_path` は `ModuleHead` の `ModulePathTok` があればそれだけを返し、ディレクトリ階層を落とす。
同ファイルの `collect_interface`（214-251 行）は 1 ファイル単位で `ModuleEntry` を作り、`pub import` を `entry.includes` に積む。
`read_imports`（361-401 行）は `env.has_module(&module)` による完全一致だけで `import` 先を判定し、見つからなければ `unknown module` エラーを返す。
共通の `languages/common/src/names.rs`（114-154 行と 264-290 行）の `NameEnv::from_interfaces` は `ModuleEntry.path` をキーに `BTreeMap` へまとめ、`expand_includes` で `entry.includes` を完全一致で展開する。

本家の koka-lang/koka（`6ae3355`）の `src/Compile/Build.hs` を調べた。
710-721 行では、ファイルが宣言する `declaredModName` は実際のモジュール名 `modName` の末尾一致であればよく、残りの上位ディレクトリ数に応じて `relativeDir` を求める。
885-917 行の `moduleNameResolve` と `searchSourceFile` は、インポート元のディレクトリと `-i` のルート列から対象モジュールの相対パスを探索する。
mimoid は `-i` の一覧を持たず入力ファイル列を受け取るため、各ファイル自身のパスと他入力ファイルとの共通ディレクトリ長からパッケージ内の近さを判定できる。

## 実装すること

### ファイルパスを含む正規モジュールパス

`languages/koka/src/lower.rs` の `module_path(path, cst)` に、ファイルパスから正規のモジュールパスを導く規則を入れる。
`ModuleHead` の宣言パス（無ければ拡張子を除いたファイル名）を `declared` とする。
次の三つの条件をすべて満たすとき、そのファイルの正規モジュールパスは拡張子を除いた入力パス成分の列（`/` や `.` などのルート前置きを除く）とする。

1. `declared` が標準ライブラリ（`std` または `std/...`）ではない。
2. 入力パスが親ディレクトリを含む（正規化後のパス成分が 2 個以上）。
3. 入力パス成分の末尾が `declared` の成分列と一致し、かつ入力パス成分の方が真に長い。

上の条件を満たさない場合（`list.kk` のような単一ファイル入力や、ファイル名と異なる `module my/core/list` を明示したファイル、および入力で上書きする `std/core/list`）は、従来どおり `declared` を正規モジュールパスとして保つ。

### 末尾一致と共通ディレクトリ長による `import` 解決

共通の `languages/common/src/names.rs` の `ModuleEntry` に `suffix_includes: bool`（既定値 `false`）を追加し、Koka フロントエンドが作る `ModuleEntry` だけで有効にする。
同じパス成分長に基づく共通解決関数 `resolve_module_by_suffix` を用意する。
要求されたモジュールパス `target` が `raw` または `env` に完全一致するならそれを返す。
一致しない場合は、末尾の成分列が `target` と一致するすべての登録済みモジュールを候補とし、呼び出し元のディレクトリ成分と各候補のディレクトリ成分の最長共通接頭辞長が最大で、その中で全体のパス長が最も短い候補を比べる。
最良の条件を持つ候補がちょうど一つだけあるときにその正規モジュールパスを返し、同率で複数ある場合は推測せず未解決（`None`）とする。

### `NameEnv` の `pub import` 展開と Koka の解決

`NameEnv::from_interfaces` は、`raw` を構築した直後、かつ `expand_includes` を呼ぶ前に、`suffix_includes` が真であるエントリの `includes` 各要素へこの末尾解決を適用する。
`std/...` のような標準ライブラリ項目は第 1 段階ではまだ `raw` に無いため未解決のまま残し、`stdlib::with_library` が標準ライブラリを合流する第 2 段階の `NameEnv::from_interfaces` で解決する。
Koka の `read_imports` は同じ解決規則で `import` 先の正規モジュールパスを求め、`Import` の `alias` にはソースに書かれた別名またはインポート文字列を、`module` には解決された正規モジュールパスを設定する。
これにより型検査と下ろしの修飾参照（`bytes/...` や `hlib/ext/bytes/...`）は既存の `resolve_qualified`（`alias` 一致と `ends_with` 一致）のまま動作する。

## 実装しないこと

- 入力ファイル列に渡されていない外部ディレクトリの自動探索やファイルシステム走査（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) の「与えた入力だけで完結する」原則を維持する）。
- `-I` や `-i` といった新しい CLI オプションの追加。
- 他のフロントエンド（OCaml、F#、Scala 3、Idris 2）の `ModuleEntry` 解決挙動の変更。

## 不変条件

- `I1`: 親ディレクトリを持ち末尾一致の短縮 `module` ヘッダを書く入力ファイルは、ディレクトリ階層を含めた一意なモジュールパスを持ち、パッケージ相対の `import` で読み込める。
- `I2`: 異なるディレクトリに同じ短縮 `module` 名（例として `pkg1/ext/list.kk` と `pkg2/components/list.kk`）を持つ複数のファイルが同時に与えられても、`NameEnv` 上で衝突せず共存する。
- `I3`: 同じ末尾名を持つ候補が複数ある場合、`import` は共通ディレクトリ接頭辞が最も長い最寄りのパッケージ内モジュールを選び、同距離で複数並ぶ場合は曖昧として解決しない。
- `I4`: 短縮 `module` ヘッダを持つモジュールを `pub import` で再公開し、さらに別パッケージから読み込んでも公開名と型エイリアスが引き継がれる。
- `I5`: 標準ライブラリをファイルで上書きする `module std/core/...` と、ディレクトリ無しの単一パス入力の既存挙動（[ADR 0052](0052-module-qualified-symbols-and-import-resolution.md) と [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)）は変わらない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `hlib/ext/bytes.kk`（`module bytes`、`pub fun f()`）を `hlib/ds/bytesb.kk`（`import hlib/ext/bytes`）から呼ぶ | `f` と `bytes/f` と `hlib/ext/bytes/f` が解決し値が返る | `I1` |
| `pkg1/ext/list.kk`（`module list`、`pub fun f() { 1 }`）と `pkg2/components/list.kk`（`module list`、`pub fun f() { 2 }`）を渡し `pkg2/main.kk` で `import list` を呼ぶ | 共通接頭辞の近い `pkg2/components/list` が選ばれ `2` が出力される | `I2`, `I3` |
| `a/dup.kk`（`module dup`）と `b/dup.kk`（`module dup`）を渡しルートの `main.kk` が `import dup` を書く | 等距離のため解決せず ``unknown module `dup` `` エラーになる | `I3` |
| `pkg/ui.kk`（`module ui`、`pub fun v() { 9 }`）、`pkg/sub/pad.kk`（`module pad`、`pub import ui`）、`main.kk`（`import pkg/sub/pad`）で `v()` を呼ぶ | `ui` の公開名 `v` が再公開を通じて解決し `9` が出力される | `I4` |
| `("list.kk", "module my/core/list")` と `("/tmp/a/list.kk", "module std/core/list")` の正規パス | 前者は `my/core/list`、後者は `std/core/list` として扱われる | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行に対するテスト（`languages/koka/tests/adr0075.rs`）がネイティブと Wasm の両方で通る。
- `A2`: 共通テスト（`adr0052` と `adr0056`）および `languages/koka` 全テストと Clippy（`-D warnings`）がエラーなく通る。
- `A3`: `HeikoRibberink/koka-hlib` と `HeikoRibberink/koka-ui` を再実行し、いずれも `unknown module` による停止が解消されることを確かめる。

## テスト設計

`languages/koka/tests/adr0075.rs` に、境界の表の各行に対応するテスト `adr0075_i1_...` から `adr0075_i5_...` を先に作成し、実装前に失敗することを確かめてから実装に入る。
実行できるテストは `assert_e2e_wasm_and_native` でネイティブと Wasm の両方を検証する。

## トレードオフ

`ModuleEntry.path` にディレクトリ階層を含めず短縮ヘッダをキーにしたまま `source_path` を別持ちする案も考えられる。
しかしその案では `pkg1/ext/list.kk` と `pkg2/components/list.kk` のように同じ短縮ヘッダを持つ 2 ファイルが `BTreeMap<ModulePath, ModuleEntry>` 上で同一キーに衝突し、`NameEnv::from_interfaces` が片方の関数や別名を上書きしてしまう。
入力パスに由来する一意なパスを `ModuleEntry.path` とし、`suffix_includes` を持つ Koka エントリだけ共通モジュール環境で末尾解決する設計にすれば、既存フロントエンドとテストの順序不変性を一切壊さずに衝突と解決の両方を最小の変更で防げる。

## 参考文献

- [ADR 0052](0052-module-qualified-symbols-and-import-resolution.md)
- [ADR 0056](0056-nested-modules-and-namespaces-in-language-frontends.md)
- [ADR 0058](0058-koka-standard-library-from-source-and-top-level-values.md)
- koka-lang/koka `6ae3355` の `src/Compile/Build.hs`（710-721 行と 885-917 行）
- 調べた版: tett23/mimoid `00dd072` の `languages/koka/src/lower.rs`（105-117 行、214-251 行、361-401 行）、`languages/common/src/names.rs`（114-154 行、264-290 行）
- 調べたライブラリ: `HeikoRibberink/koka-hlib`（`hlib/ext/bytes.kk`、`hlib/ds/bytesb.kk`、`hlib/ds/indexed.kk`、`hlib/ds/matrix.kk`）、`HeikoRibberink/koka-ui`（`ui.kk`、`rect.kk`、`components/padding.kk`、`components/list.kk`）
