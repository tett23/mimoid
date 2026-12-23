# ADR 0215: Haskell の `Data.Version` を足し、`Paths_*` を渡された名前と版から作る

Status: accepted-pending {"depends":["docs/adr/0189-tell-the-haskell-frontend-which-extensions-are-on.md","docs/adr/0190-check-the-type-of-haskell-exceptions.md","docs/adr/0196-write-haskell-handles-to-their-own-files.md","docs/adr/0197-complete-the-general-haskell-modules.md"]}

## 文脈

Haskell のプログラムは、自分の版を `Paths_<パッケージの名前>` というモジュールから読む。
このモジュールは、ソースには無い。
cabal がビルドのときに、`.cabal` の名前と版から作る。
型は `Data.Version` の `Version` である。

mimoid には、どちらも無い。
peg-hs のコマンドと C のライブラリは、版を表示するためにこの二つを使うので、コンパイルできない。

`Data.Version` は、base のソースを写せば足りる。
決めなければならないのは、`Paths_*` を誰が作るかである。
mimoid は cabal ではなく、`.cabal` も読まないと [ADR 0189](0189-tell-the-haskell-frontend-which-extensions-are-on.md) が決めている。

## 調査した事項

調べた版は、mimoid main `e123a64` のリリースビルド、GHC 9.10.3（base 4.20.2.0）と、同梱の Cabal のライブラリである。
調査は 2026-12-23 に、macOS の aarch64 で行った。

### 使う所

| 使う所 | 使う名前 |
| --- | --- |
| peg-hs `758ba17` の `packages/peg-cli/app/Main.hs:14,50` | `showVersion`、`version` |
| 同 `packages/peg-cli/app/Command/Parse.hs:32,315` | 同じ |
| 同 `packages/peg-clib/src/Peg/CLib.hs:27,157` | 同じ |

golem-layout と peg-hs から届く 179 個のモジュールのうち、`Data.Version` と `Paths_*` が無いために止まるのは 4 個である。

golem の全体が固定する外部の 157 パッケージの、試験を除いたソースも数えた。

| 名前 | 使うパッケージ |
| --- | --- |
| `Data.Version` | 8 個 |
| `Paths_*` | 2 個（skylighting と zip-archive）。どちらも実行形式のソースで、`version` だけを使う |
| `getDataFileName`、`getDataDir` などの `Paths_*` の関数 | 0 個 |
| `PackageInfo_*` | 0 個 |

`.cabal` に `data-files` を書くものは 2 個（colour と text-rope）あるが、`Paths_*` を import しない。

### cabal が作るもの

小さなパッケージ `my-pkg` を作り、同梱の Cabal でビルドした。
作られた `Paths_my_pkg` は、次の 8 個を公開する。

| 名前 | 中身 |
| --- | --- |
| `version` | `Version [0,1,0,0] []`。`.cabal` の `version` の数の並び |
| `getBinDir`、`getLibDir`、`getDynLibDir`、`getDataDir`、`getLibexecDir`、`getSysconfDir` | 環境変数 `my_pkg_bindir` などがあればその値、無ければ、設定のときに決めたインストール先 |
| `getDataFileName` | `getDataDir` の後に、区切りとファイルの名前を続ける |

パッケージの名前の `-` は、モジュールの名前と環境変数の名前で `_` になる。

`.cabal` の `name` と `version` に、Cabal は次の制限を持つ。
`version` の一つの数は 9 桁までで、`999999999` は通り、`1234567890` は読み取りの誤りになる。
`01` も誤りになる。
`name` は、`1a` と `é` を受け付け、`my_pkg`、`my-1`、`a--b` を拒む。

環境変数 `my_pkg_datadir=/tmp/dd` を付けて動かすと、`getDataFileName "d.txt"` は `/tmp/dd/d.txt` を返した。
付けないときは、インストールしていなくても、インストール先のパスを返した。
ファイルがあるかは調べない。
環境変数が空の文字列のときは、`d.txt` だけを返した。

### `Data.Version`

base の `Data.Version` は、`Version`、`showVersion`、`parseVersion`、`makeVersion` だけを公開する。

- `==` は、`versionTags` の順を無視する。
  `Version [1] ["a","b"] == Version [1] ["b","a"]` は `True` である。
- `compare` は、`versionBranch` だけを比べる。
- `parseVersion` は、`Text.ParserCombinators.ReadP` を使う。
  `ReadP` は、[ADR 0197](0197-complete-the-general-haskell-modules.md) の段 4 が足す。

### 試作

`parseVersion` と `Read` を除いた `Data.Version` と、`version` だけの `Paths_my_pkg` を、利用者のファイルとして main に渡した。
`putStrLn (showVersion version)` は、GHC と同じ `0.1.0.0` を出した。
`Paths_*` を渡さないときは、`unknown module 'Paths_x'` になる。

### emet と `.cabal`

emet は、Haskell の依存を取り込むときに `.cabal` を読む。
読むのは、`default-extensions`、`default-language`、無名の `library` の `hs-source-dirs` である（emet `4d3ab5a` の `src/haskell_import.rs`、`tett23/emet ADR 0111` と `0123`）。
`name` と `version` は読んでいない。
`.hs` のファイルだけを集めるので、cabal が作るモジュールは見つからない。

## 実装すること

### 1. `Data.Version`

base 4.20.2.0 の `Data.Version` を、ソースから写して足す。
`NOTICE` は 0197 の 9 節に従って書く。

`Version` のインスタンスは、GHC と同じ `Eq`、`Ord`、`Show`、`Read` とする。
`Generic` は [ADR 0221](0221-support-the-rest-of-ghc2021.md) の `DeriveGeneric`、`IsList` は [ADR 0183](0183-support-the-ghc-extensions-of-golem-and-peg-hs.md) の 13 節の後に足す。
[ADR 0207](0207-add-haskell-data-binary.md) が型を待っている `Version` の `Binary` は、0207 の側で足す。

### 2. パッケージの名前と版を渡す指定

`mimoid-hs` に、オプション `--package <名前>=<版>` を足す。
複数のパッケージのために、繰り返して書ける。

```console
$ mimoid-hs --package peg-cli=0.1.0.0 app/*.hs -o peg-hs --emit exe
```

API では、`HaskellCompileOptions` の `packages` で渡す。
mimoid は `.cabal` を読まず、呼び出し元が名前と版を渡す。
拡張の名前を渡す 0189 と、同じ分担である。

次のものは誤りにする。

- 名前が、cabal のパッケージの名前の形でない。
  ASCII の英数字の並びを `-` でつないだもので、どの並びにも英字が一つはある。
  Cabal は `é` のような文字も受け付けるが、環境変数の名前にも使うので、受け付けない。
- 版が、0 以上の整数を `.` でつないだものでない。
  どの整数も、Cabal と同じく 9 桁までで、余分な先頭の `0` を持たない。
- 同じ名前が二度ある。

ほかの言語のコマンドは、このオプションを知らないオプションとして拒む。

### 3. `Paths_*` を作る

`--package` で渡された名前ごとに、`Paths_<名前>` のモジュールを使えるようにする。
名前の `-` は `_` に替える。

モジュールは、`import` されたときだけ、フロントエンドがソースを文字列で作って読む。
作るソースは、次のとおりである。
`my-pkg` の `0.1.0.0` の例で示す。

```haskell
module Paths_my_pkg
  ( version
  , getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir
  , getDataFileName, getSysconfDir
  ) where

import Data.Version (Version (..))
import System.Environment (getEnv)
import Prelude

version :: Version
version = Version [0,1,0,0] []

getBinDir, getLibDir, getDynLibDir, getDataDir, getLibexecDir, getSysconfDir :: IO FilePath
getBinDir     = getEnv "my_pkg_bindir"
getLibDir     = getEnv "my_pkg_libdir"
getDynLibDir  = getEnv "my_pkg_dynlibdir"
getDataDir    = getEnv "my_pkg_datadir"
getLibexecDir = getEnv "my_pkg_libexecdir"
getSysconfDir = getEnv "my_pkg_sysconfdir"

getDataFileName :: FilePath -> IO FilePath
getDataFileName name = do
  dir <- getDataDir
  pure (dir `joinFileName` name)
```

`joinFileName` は、cabal の作るものと同じ定義を、公開せずに置く。
区切りは、[ADR 0212](0212-complete-haskell-directory-and-filepath.md) の `System.FilePath` と同じく、全ての対象で `/` とする。

環境変数が無いときは、`getEnv` の `isDoesNotExistError` の例外になる。
mimoid にはインストールの段が無く、cabal の「設定のときに決めたインストール先」に当たる値が無いためである。
作ったパスを返すと、無いファイルを後で開こうとして、原因の分からない誤りになる。

作ったモジュールは、標準ライブラリと同じに扱う。
渡された拡張と `CPP` の名前を当てず、`StrictHaskell2010` の検査もしない。
診断でのファイルの名前は、`<Paths_my_pkg>` とする。

作ったソースには、[ADR 0197](0197-complete-the-general-haskell-modules.md) の 10 節の、前もって作った構文木が無い。
このため、利用者のモジュールと同じ構文解析器で読む。
構文解析器を渡す入口では、渡されたものを使う。
`Data.Version` は基本ライブラリのモジュールなので、0197 の段 2 の後は、木もコミットする。

利用者が渡したソースか、`external_symbols` に同じ名前のモジュールがあれば、そちらを使い、作らない。
cabal が作ったファイルを渡す使いかたを残すためである。

基本ライブラリのモジュールを一つだけコンパイルする `compile_base_library_module_with_parser_and_options` は、`Paths_*` を受け付けない。
`Paths_*` は、それを import するプログラムと一緒にコンパイルする。

`version` だけを使うプログラムは、環境変数を読むホスト効果を含まない。
0196 では、環境変数を読む関数に届くプログラムが、`EmitKind::Exe` でビルドの誤りになる。
このため、`get` で始まる関数に届くプログラムは `EmitKind::Exe` で誤りになり、`version` だけなら動く。

### 4. 渡し忘れの診断

`Paths_` で始まるモジュールが見つからないときは、今の誤りの後に次の行を足す。

```text
haskell: unknown module 'Paths_x'
note: cabal generates this module; pass --package <name>=<version> (ADR 0215)
```

`external_symbols` に無い `Paths_*` を import したときの、二つ目の `unknown module` の誤り（`languages/haskell/src/program.rs:1005`）にも、同じ行を足す。

API から呼ぶときも同じ文面とする。

### 5. emet

emet は、`.cabal` の `name` と `version` を読み、`packages` で渡す。
読む `.cabal` は、`default-extensions` を読むものと同じとする。
この変更は emet の ADR（`tett23/emet ADR 0167`、提案中）で決め、emet の PR で行う。

この ADR の実装は、`packages` を足すところまでである。

### 段

| 段 | 内容 | 前に要るもの |
| ---: | --- | --- |
| 1 | 1 節のうち `parseVersion` と `Read` を除くもの。2 節、4 節。3 節のうち `version` | 無い |
| 2 | 3 節の `get` で始まる関数 | 0190、0196 の段 2 |
| 3 | `parseVersion` と、`Version` の `Read` | 0197 の段 4 |

段 1 と段 2 の間は、`getDataDir` などを import すると、その名前が無い誤りになる。
段 1 で、peg-hs が使う名前は全てそろう。

### 仕様書

[仕様](../specifications.md)の標準のライブラリの一覧に `Data.Version` を、`mimoid-hs` のオプションの節に `--package` を足す。
`Paths_*` の、cabal と違う所（インストール先が無いこと）も書く。
`mimoid-hs` の使いかたの表示にも、`--package` を足す。

### ほかの ADR との関係

- 0197 の「実装しないこと」のうち、`Data.Version` を、この ADR が足す。
- 0189 の「cabal ファイルを mimoid は読まない」は変えない。
  `HaskellCompileOptions` と `mimoid-hs` のオプションを、一つずつ足すだけである。

## 実装しないこと

- `.cabal` を読むこと。
- `PackageInfo_*`。
  Cabal が作る同じ仲間のモジュールで、概要やホームページも持つ。
  調べた範囲で、使うものが無い。
- インストール先を渡すオプション。
  要るプログラムは、環境変数で渡せる。
- `data-files` を実行形式に埋め込むこと。
- `CPP` の `VERSION_<名前>` と `MIN_VERSION_<名前>` を、`--package` から作ること。
  これは依存先のパッケージの版で、自分の版ではない。
- `autogen-modules` に書かれた、パッケージごとの `Setup.hs` が作るモジュール。

## 型とデータ構造

```rust
/// A package whose `Paths_` module the frontend makes (ADR 0215).
pub struct HaskellPackage {
    /// The name in the `.cabal` file, with its hyphens.
    pub name: String,
    /// The numbers of the version: at least one, each below 10^9.
    pub version: Vec<u32>,
}

pub struct HaskellCompileOptions {
    // the fields of today
    pub packages: Vec<HaskellPackage>,
}
```

```haskell
module Data.Version (Version (..), showVersion, parseVersion, makeVersion) where

data Version = Version { versionBranch :: [Int], versionTags :: [String] }
```

API でも、2 節の検査をする。

## CLI の呼び出しとヘルプ

呼び出しの例は、2 節に書いた。
`mimoid-hs --help` の `-D` の行の後に、次の行を足す。

```text
  --package <name>=<version>            make Paths_<name> for this cabal package; repeatable
```

## 不変条件

- I1: `Data.Version` の公開の関数とインスタンスは、GHC 9.10.3 と同じ値を返す。
- I2: `--package <名前>=<版>` を渡すと、`Paths_<名前>` の `version` は、cabal が同じ `.cabal` から作るものと等しい。
- I3: `get` で始まる関数は、環境変数があれば cabal の作るものと同じ値を返し、無ければ `isDoesNotExistError` の例外になる。
  作ったパスを返さない。
- I4: 利用者のソースにある `Paths_*` は、作るものより優先する。
- I5: `Paths_*` を import しないプログラムの出力は、`--package` の有無で変わらない。
- I6: 正しくない名前と版は、コンパイルの前に誤りになる。
  渡していない `Paths_*` の import は、4 節の `note` の付いた誤りになる。
- I7: `Paths_*` の `version` だけに届くプログラムの出力は、環境変数を読むホスト効果を含まない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Version [1] ["a","b"] == Version [1] ["b","a"]` | `True` | I1 |
| `showVersion (Version [1,2] ["x"])` | `1.2-x` | I1 |
| `readP_to_S parseVersion "1.2-x"` の、残りが空のもの | `Version [1,2] ["x"]` | I1 |
| `--package my-pkg=0.1.0.0` と `showVersion version` | `0.1.0.0` | I2 |
| `my_pkg_datadir=/tmp/dd` と `getDataFileName "d.txt"` | `/tmp/dd/d.txt` | I3 |
| `my_pkg_datadir` が空の文字列の `getDataFileName "d.txt"` | `d.txt` | I3 |
| `my_pkg_datadir=/tmp/dd/` と `getDataFileName "d.txt"`、`getDataFileName ""` | `/tmp/dd/d.txt`、`/tmp/dd/` | I3 |
| `my_pkg_datadir` が無い `getDataDir` | `isDoesNotExistError` が `True` の例外 | I3 |
| `--package` と、版が違う利用者の `Paths_my_pkg` | 利用者の版 | I4 |
| `main = print 1` に `--package` を付けたものと付けないもの | 同じ出力 | I5 |
| `--package my-pkg`、`=1.0`、`my_pkg=1.0`、`my-1=1.0`、`my-pkg=1.x`、`my-pkg=01`、`my-pkg=1234567890`、`my-pkg=` | 誤り | I6 |
| `--package my-pkg=999999999`、`--package 1a=0` | 受け付ける | I2 |
| `version` だけを使うプログラムを `EmitKind::Exe` で作る | 動く | I7 |
| `--package a=1 --package a=2` | 誤り | I6 |
| `--package` を渡さずに `import Paths_x` | 4 節の `note` が付いた誤り | I6 |

## 受けいれ条件

- A1: 段 1 の後、peg-hs の `Main.hs`、`Command/Parse.hs`、`Peg/CLib.hs` の誤りから、`Data.Version` と `Paths_*` が無くなる。
- A2: 段 1 の後、`--package my-pkg=0.1.0.0` を渡したプログラムの版の表示が、cabal でビルドしたものと一致する。
- A3: 段 2 の後、環境変数を付けた 6 個のディレクトリと `getDataFileName` の値が、cabal でビルドしたものと一致する。
- A4: 段 3 の後、`Data.Version` の公開の名前が、GHC と全て一致する。

## テスト設計

| 試験 | 中身 | 確かめるもの |
| --- | --- | --- |
| `adr0215_i1_data_version_matches_ghc` | 比較、表示、読み取りを、GHC の出力の写しと比べる | I1、A4 |
| `adr0215_i2_paths_version_matches_cabal` | 名前の `-` の置き換え、二つのパッケージ | I2、A2 |
| `adr0215_i4_caller_paths_module_wins` | 利用者のソースの `Paths_*` | I4 |
| `adr0215_i3_directories_from_environment` | 環境変数がある時と無い時 | I3、A3 |
| `adr0215_i6_option_errors` | 名前と版の誤り、重なり、`note` の文面 | I6 |
| `adr0215_i5_unused_package_changes_nothing` | 出力がバイトで一致する | I5 |
| `adr0215_i7_version_only_reads_no_environment` | mcor にホスト効果の宣言が無い。`EmitKind::Exe` でも動かす | I7 |

cabal の出力は、試験のデータとしてコミットする。
CI では cabal を動かさない。

## トレードオフ

### `Paths_*` を誰が作るか

| 案 | 良い所 | 悪い所 |
| --- | --- | --- |
| `mimoid-hs` が `.cabal` を読む | 利用者は何も渡さなくてよい | 0189 の決定に反する。emet が既に読んでいるので、読みかたが二つになる |
| emet が作る | 渡す仕組みが要らない | `mimoid-hs` だけを使う人には効かない。base の型と名前に合わせたソースを、mimoid の外に置くことになる |
| 利用者が渡す | mimoid は `Data.Version` を足すだけで済む | パッケージごとに、作るファイルを手で書くか、cabal を先に動かすことになる |
| 名前と版を渡し、`mimoid-hs` が作る（採る案） | `.cabal` を読む所は呼び出し元だけになり、作る所は mimoid だけになる | オプションが一つ増える。`mimoid-hs` を直に使う人は、版を書く |

`Paths_*` の中身は、名前と版だけで決まる。
`.cabal` の `name` と `version` は `if` の中に書けないので、取り出すのは易しい。
それでも mimoid が読むと、どの `.cabal` を読むかを決める規則も要る。
emet は、その規則を既に持っている。

利用者が渡す案は、採る案の中にも残る。
利用者の `Paths_*` を優先するので、cabal が作ったファイルをそのまま渡せる。
ただし、cabal の作るファイルは `CPP`、`Control.Exception`、`getEnv` を使うので、0190 と 0196 の後に動く見込みである（推測）。

### インストール先の代わりに、作ったパスを返す案

実行形式のあるディレクトリや、今のディレクトリを返せば、例外にならない。
しかし、cabal でビルドしたときと違うパスになり、利用者は違いに気付けない。
調べた範囲に使うものが無いので、誤りにして、要るときに決め直す。

### `Data.Version` だけを足す案

peg-hs の 4 個のモジュールは、`Paths_*` も要るので通らない。

### 一般のコードに役立つか

一般のコードに役立つ。
`--version` を持つコマンドの多くは、`Paths_*` から版を読む（推測）。
157 パッケージの多くはライブラリなので、使う数は 2 個と少ない。
`Data.Version` は、8 個のパッケージが使う。

## 参考文献

- [base 4.20.2.0 の `Data.Version`](https://hackage.haskell.org/package/base-4.20.2.0/docs/Data-Version.html)
- [Cabal User Guide: Accessing data files from package code](https://cabal.readthedocs.io/en/stable/cabal-package-description-file.html#accessing-data-files-from-package-code)
- [Cabal の `Paths_pkg.template.hs`](https://github.com/haskell/cabal/blob/master/templates/Paths_pkg.template.hs)
- [`tett23/emet ADR 0111`](https://github.com/tett23/emet/blob/main/docs/adr/0111-haskell-import-safe-sugar-and-cabal-config.md)
- [`tett23/emet ADR 0123`](https://github.com/tett23/emet/blob/main/docs/adr/0123-mimoid-tuple-ord-ascii-escapes-and-cabal-source-dirs.md)
