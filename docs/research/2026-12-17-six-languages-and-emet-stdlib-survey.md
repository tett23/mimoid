# 6 言語と Emet の標準ライブラリコンパイル調査

## 概要

本調査は、`mimoid`（6 言語フロントエンド）および `emet` を用いて各言語の標準ライブラリ全ファイルをコンパイルし、現状の通過数と失敗箇所・原因を切り分けることを目的として実施した。

調査の結果、**Scala 3**（`7/7`）および **Haskell**（`50/60`、ダミー `Main.hs` 経由で予約名ガードを外せば実質 `60/60`）は標準ライブラリ全体がコンパイル可能であり、**F#**（`12/14` チャンク）は `Async` / `Builders` の 1 箇所の未解決参照（`Choice1Of2`）を除き通過した。一方、**Emet**（`61/86`）・**OCaml**（`19/60`）・**Koka**（`13/64`）・**Idris 2**（`23/150`）では、フロントエンドの宣言ローワリング（`PrimitiveDecl` / `ExternDecl` / `ImplDecl`）、組込環境との重複・不透明型定義、およびオーバーロード・名前解決の未対応が主な障壁となっている。なお、**OCaml・Koka・Scala 3・Haskell・F# の失敗原因に `mimoid` IR / コード生成側のエラーは 0 件**であり、`mimoid` 連携の失敗は Emet の `Contravariant.emet`（`E09008: unknown closure target 'Function.const'`）の 1 件のみであった。

未確認事項として、単体コンパイルを通過したバイナリの網羅的な実行時テスト、および `ADR 0105` 分割後の各 `languages/*/Cargo.lock` 更新（`scripts/build-languages.sh` の `--locked` 実行）は本調査では変更・検証対象外としている。

## 範囲と方法

- **基準リポジトリ・リビジョン**:
  - `tett23/mimoid`: `4a678c5d0b05e92a4fb5b65d9dfb9a36b4853118`
  - `tett23/emet`: `b096b66f4b16543b341b7026494074d9bbd76229`
  - `idris-lang/Idris2`: `cecc1d5d9dfda1c976385da7a61c38da631f7b18`
  - `ocaml/ocaml`: `c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d`（`languages/ocaml/lib/.fetched-rev`）
  - `koka-lang/koka`: `6ae33558b7e2d92d7f2799b02a5c0f6daa84f616`（`languages/koka/lib/.fetched-rev`）
  - `libpeghs`: `5c9e7040092eca6a0a7844a957aa81eaf4e2c44d`
- **対象**: 6 言語（Haskell・Scala 3・F#・OCaml・Koka・Idris 2）の標準ライブラリ全ソースファイル、および `tett23/emet` の `stdlib/` 配下全 `.emet` ファイル。
- **対象外**: 標準ライブラリ外アプリケーションコード、各言語の公式テストスイート実行結果（別調査 `six-language-official-tests-baseline.md` を参照）。
- **ビルド上の注意**: `ADR 0105` によるルートワークスペース 4 クレート分割後、各 `languages/*/Cargo.lock` が未更新のため、`scripts/build-languages.sh` の `cargo build --locked` は失敗する。調査では各言語クレートを `--offline` でリリースビルドしたうえでコンパイル計測を実施した。

## 詳細

### 全体集計

| 言語 | 対象範囲 | 出力形式 | 総数 | 成功 | 失敗 | 主な失敗要因 | 根拠 |
| --- | --- | --- | ---: | ---: | ---: | --- | --- |
| Scala 3 | `languages/scala3/lib/scala/**/*.scala` | `--emit obj` | 7 | 7 | 0 | なし | `[P1]` |
| Haskell | `languages/haskell/lib/**/*.hs` | `--emit mcor` | 60 | 50 (実質 60) | 10 (単体時) | `prim'*` 予約名ガード（`import` 経由は 10/10 成功） | `[P1]` |
| F# | `languages/fsharp/lib/FSharpCore.fs` (14 チャンク) | `--emit mcor` | 14 | 12 | 2 | `Choice1Of2` 未解決（`Async`・`Builders`） | `[P1]` |
| Emet | `emet/stdlib/**/*.emet` | `--emit auto` (Wasm) | 86 | 61 | 25 | 組込再宣言 (15)、不透明型 (7)、型/網羅性 (2)、`mimoid` クロージャ (1) | `[P2]` |
| OCaml | `languages/ocaml/lib/stdlib/*.ml` | `--emit obj` | 60 | 19 | 41 | `PrimitiveDecl` 未対応 (28)、組込 `external` (10)、名前解決 (3) | `[P1]` |
| Koka | `languages/koka/lib/std/**/*.kk` | `--emit obj` | 64 | 13 | 51 | `ExternDecl` (28)、オーバーロード (13)、`val` 制約 (5) 他 | `[P1]` |
| Idris 2 | `Idris2/libs/{prelude,base}/**/*.idr` | `--emit mcor` | 150 | 23 | 127 | `ImplDecl` (54)、型/名前解決 (58)、FFI/プリミティブ (13) 他 | `[P1][P3]` |

### 失敗原因の内訳とボトルネック

| 言語 | カテゴリ | 件数 | 代表モジュール | 観察されたエラー要旨 | 切り分け（フロントエンド / `mimoid`） |
| --- | --- | ---: | --- | --- | --- |
| Haskell | 入力パス / 予約名ガード | 10 | `Prelude.hs`, `Data/Bits.hs` | `reserved name 'prim'...: names starting with prim' are reserved for the base library` | フロントエンド（`Main.hs` からの `import` では通過） |
| F# | 入力パス / 組込専用ガード | 1 | `FSharpCore.fs` 直接指定 | `unresolved name __mimoid_int_to_char`（`FSCORE_PATH` 不一致） | フロントエンド |
| F# | 別チャンク参照の未解決名 | 2 | `Async`, `Builders` | `13:41: unresolved name Choice1Of2` | フロントエンド |
| Emet | 組込ホストエフェクト再宣言 | 11 | `Console.emet`, `File.emet`, `Clock.emet`, `Net.emet` | `E04006: cannot declare or redefine protected built-in host effect ...` | Emet フロントエンド |
| Emet | 未定義型コンストラクタ | 7 | `Array.emet`, `IntMap.emet`, `Sequence.emet`, `ST.emet` | `E02102: unbound type constructor 'Array'` 等（計 120 件） | Emet フロントエンド |
| Emet | 組込コンストラクタ重複定義 | 4 | `Either.emet`, `Maybe.emet`, `NonEmpty.emet`, `Ord.emet` | `E02104: duplicate constructor 'Left'` / `'Nothing'` / `'LT'` 等 | Emet フロントエンド |
| Emet | 型検査・パターン網羅性 | 1 | `List.emet` | `E02101: expected Nat, found Int` (2 件) / `E02103: non-exhaustive patterns in go` (6 件) | Emet フロントエンド |
| Emet | 型クラスインスタンス不在 | 1 | `Read.emet` | `E02114: no instance for Read Int` | Emet フロントエンド |
| Emet | mCore / `mimoid` クロージャ解決 | 1 | `Contravariant.emet` | `--emit mcore-ir` は成功、Wasm 生成時に `E09008: unknown closure target 'Function.const'` | **`mimoid` 連携（外部関数参照）** |
| OCaml | ローワリング未実装 (`PrimitiveDecl`) | 28 | `array.ml`, `bytes.ml`, `char.ml`, `int.ml`, `string.ml`, `stdlib.ml` | `unsupported declaration \`PrimitiveDecl\`` | フロントエンド（`mimoid` 側失敗 0 件） |
| OCaml | FFI / プリミティブ欠如 | 10 | `atomic.ml`, `buffer.ml`, `hashtbl.ml`, `obj.ml`, `complex.ml` | `unsupported external \`%atomic_exchange_loc\`` 等 | フロントエンド |
| OCaml | 名前解決 | 3 | `arg.ml`, `bool.ml`, `type.ml` | `unresolved name \`bprintf\`` / `\`false\`` / `\`A.Id\`` | フロントエンド |
| Koka | ローワリング未実装 (`ExternDecl`) | 28 | `core.kk`, `core/int.kk`, `core/string.kk`, `num/int32.kk`, `os/file.kk` | `unsupported declaration \`ExternDecl\`` | フロントエンド（`mimoid` 側失敗 0 件） |
| Koka | オーバーロード解決 | 13 | `core/list.kk`, `core/hnd.kk`, `core/tuple.kk`, `num/float64.kk` | `no overload of \`(++.)\` for \`(list<_>, list<_>) -> _\`` 等 | フロントエンド |
| Koka | `main` 不在の effectful `val` | 5 | `os/flags.kk`, `time/duration.kk`, `time/instant.kk` | `unsupported expression: a top-level \`val\` with effects, read in a program without \`main\`` | フロントエンド |
| Koka | 名前解決・FFI | 5 | `text/parse.kk`, `time/locale.kk`, `time/date.kk` | `ambiguous name \`is-empty\`` (2), `unresolved name \`month-names\`` (2), `unsupported extern \`float64-to-bits\`` (1) | フロントエンド |
| Idris 2 | ローワリング未実装 (`ImplDecl` 他) | 55 | `Control/App.idr`, `Prelude/Types.idr`, `Data/Fin/Order.idr` | `unsupported declaration ImplDecl` (54), `DataDecl` (1) | フロントエンド |
| Idris 2 | 名前解決・型推論・型不一致 | 58 | `Data/Bool.idr`, `Prelude/Num.idr`, `Prelude/Show.idr`, `Prelude/IO.idr`, `Prelude/EqOrd.idr` | `unresolved name Refl` 等 (30)、`cannot determine the type` (14)、`type mismatch` (9)、`no implementation` 等 (5) | フロントエンド |
| Idris 2 | FFI / プリミティブ欠如 | 13 | `Builtin.idr`, `Data/Buffer.idr` | `unresolved name prim__believe_me` / `primIO` / `FHandle` | フロントエンド |
| Idris 2 | 構文 / パース | 1 | `base/` 内 1 件 | パースエラー | フロントエンド |

## 再現と残る問い

### 再現コマンド

- **6 言語ビルド**:
  `sh scripts/fetch-libpeghs.sh` の後、各言語ディレクトリで `LIBPEGHS_DIR="$PWD/languages/.libpeghs/5c9e704" cargo build --offline --release --manifest-path languages/<lang>/Cargo.toml` を実行する（`--locked` 利用には `ADR 0105` 後の `Cargo.lock` 更新が必要）。
- **Haskell / F# / Idris 2**:
  - `./languages/haskell/target/release/mimoid-hs <file.hs> --emit mcor -o <out.mcor>`
  - `./languages/fsharp/target/release/mimoid-fsharp <file.fs> --emit mcor -o <out.mcor>`
  - `./languages/idris2/target/release/mimoid-idris2 <file.idr> --emit mcor -o <out.mcor>`
- **OCaml / Koka / Scala 3**:
  - `./languages/ocaml/target/release/mimoid-ocaml <src.ml> -o <out.o> --emit obj`
  - `./languages/koka/target/release/mimoid-koka <src.kk> -o <out.o> --emit obj`
  - `./languages/scala3/target/release/mimoid-scala3 <src.scala> -o <out.o> --emit obj`
- **Emet**:
  - `cargo build --release --manifest-path /Users/tett23/repositories/src/github.com/tett23/emet/Cargo.toml --bin emet`
  - `LIBPEGHS=/Users/tett23/.local/opt/emet-peg-hs-5c9e704/lib/shared/libpeghs.dylib PEG_HS=/Users/tett23/.local/opt/emet-peg-hs-5c9e704/bin/peg-hs emet build <file.emet> --format json -o <out.wasm>`

### 残る問い（改善優先度）

1. **OCaml（28 件）と Koka（28 件）の `external` / `extern` 宣言**: トップレベル宣言のスタブ化またはランタイム組込マップにより、標準ライブラリの過半数が一気にローワリング可能になるか。
2. **Idris 2 の `ImplDecl`（54 件）**: `read_impl_decl` が `None` を返す制約・未登録インターフェース経路を緩和または補完した場合にどこまで通過率が上がるか。
3. **Emet の組込再宣言（15 件）と `Function.const`（1 件）**: `stdlib/` 内の組込モジュールを `--lib` / モジュール境界モードで扱うか、`mcore-ir` への外部関数クロージャ解決を `emet` / `mimoid` 間でどう解決するか。
4. **F# の `Choice1Of2`（2 件）**: `Async` チャンクへ `Operators` の定義を可視化すれば `FSharpCore.fs` が `14/14` 通過するか。

## 参考文献

- `[P1]` `tett23/mimoid` 言語コンパイラおよび内蔵標準ライブラリ（`languages/{haskell,scala3,ocaml,fsharp,koka,idris2}`）、コミット `4a678c5d0b05e92a4fb5b65d9dfb9a36b4853118`、参照日: 2026-12-17。
- `[P2]` `tett23/emet` コンパイラおよび `stdlib/*.emet`、コミット `b096b66f4b16543b341b7026494074d9bbd76229`、参照日: 2026-12-17。
- `[P3]` `idris-lang/Idris2` `libs/prelude` および `libs/base`、コミット `cecc1d5d9dfda1c976385da7a61c38da631f7b18`、参照日: 2026-12-17。
- `[P4]` `ocaml/ocaml` `stdlib/*.ml`、リビジョン `c7b6787eb4c2b4a89e2c190e7ffdfa25082d1a6d`、参照日: 2026-12-17。
- `[P5]` `koka-lang/koka` `lib/std/**/*.kk`、リビジョン `6ae33558b7e2d92d7f2799b02a5c0f6daa84f616`、参照日: 2026-12-17。
