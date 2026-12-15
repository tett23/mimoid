# Koka の標準ライブラリと多重定義の実装後のライブラリ検査

## 概要

[ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) と [ADR 0061](../adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の受けいれ条件 `A3` を確かめるため、選んだ Koka の 10 個のライブラリを `mimoid-koka` でコンパイルし直した。
検証の結果、10 個のライブラリの標準エラーに `ValDecl` と `unresolved name` は一つも現れなくなった。
したがって、標準のライブラリの名前の未解決と最上位の `val` で止まるファイルを無くすという [ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) の `A3`、および両 ADR の実装後の検査結果を記録するという [ADR 0061](../adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の `A3` は満たされた。

一方で、10 個のライブラリはすべて終了コード 1 で止まり、残った最初のエラーは曖昧な名前や過不足のある多重定義、モジュールの見つからない `import`、構文エラーに移った。
これらの残るエラーは、演算子の形をした暗黙の引数の構文、型別名の未展開、未対応の名前付き通常引数、関数値の型推論の遅延順序など、両 ADR の実装範囲の外にある構文や型検査の制約に由来する。

## 範囲と方法

検査の対象は、[6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)で選んだ Koka の 10 個のライブラリと、その依存ファイルを並べた一覧（合計 255 ファイル）である。
コンパイラには `mimoid` の `main`（コミット `f852b9f`）で `libpeghs` `0.1.0-rc10` を用いて `CARGO_INCREMENTAL=0 cargo build --manifest-path languages/koka/Cargo.toml --release --locked` でビルドした `mimoid-koka` を使った。
この版には [ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md)、[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md)、[ADR 0061](../adr/0061-koka-type-directed-overloads-and-implicit-parameters.md)、および [ADR 0065](../adr/0065-koka-int-finally-and-float-show-match-koka.md) の実装が含まれる。

実行環境は `aarch64-apple-darwin`（macOS）である。
各ライブラリについて 2026-12-15 に一覧のすべての入力ファイルを一度に渡し、1800 秒の制限時間のもとでオブジェクト生成（`--emit obj --no-opt`）を実行して終了コードと標準エラーの最初の行を記録した。
比較対象として、初期検査の失敗傾向は[6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)および [ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) を参照し、残った各エラーの原因は対象ライブラリの該当ソースとコンパイラの実装を読んで確認した。

## 結果と詳細

10 個のライブラリはすべて 6 秒から 19 秒で終了し、時間切れは無かった。
全 10 個の標準エラー出力に対して `ValDecl` と `unresolved name` を検索したが、一致は無かった。
各ライブラリの入力ファイル数、終了コード、実行時間、最初のエラー、および特定した原因は次の表のとおりである。

| ライブラリ | ファイル数 | 終了コード | 時間 | 最初のエラー | 特定した原因 |
| --- | ---: | ---: | ---: | --- | --- |
| `cladam/klap` | 7 | 1 | 12s | `src/parse.kk:169:43`: ``ambiguous name `string` `` | 関数値引数 `map(string)` を `map` 選定前に解決するため |
| `Eric-Song-Nop/kokaine` | 40 | 1 | 19s | `packages/core/src/kokaine/control.kk:60:13`: ``ambiguous name `(==)` `` | 暗黙引数 `?(==)` が文法で通常引数になり束縛されないため |
| `HeikoRibberink/koka-hlib` | 18 | 1 | 7s | `hlib/ds/bytesb.kk:9:1`: ``unknown module `hlib/ext/bytes` `` | `hlib/ext/bytes.kk` が `module bytes` と宣言しているため |
| `HeikoRibberink/koka-ui` | 23 | 1 | 6s | `koka-hlib-16c8f25/hlib/ds/matrix.kk:3:1`: ``unknown module `hlib/ds/indexed` `` | `hlib/ds/indexed.kk` が `module indexed` と宣言しているため |
| `koka-community/html` | 6 | 1 | 6s | `html/core-components.kk:22:3`: ``no overload of `classcomponent` `` | 非暗黙の名前付き引数 `classes=classes` を位置引数と扱うため |
| `koka-community/reactives` | 1 | 1 | 6s | `reactives/reactives.kk:399:62`: ``ambiguous name `cancel` `` | 型別名 `subscriptions` を展開せず要素型が未定となるため |
| `koka-community/std` | 64 | 1 | 15s | `std/cextern.kk:217:3`: ``ambiguous name `with-c-string` `` | 遅延検査する `fn(p) ...` が両候補と単一化するため |
| `koka-lang/koka` | 81 | 1 | 15s | `lib/std/time/ut1.kk`: `syntax error` | `Koka.hpeg` が未対応の構文を含むため |
| `samosica/compkoka` | 12 | 1 | 8s | `src/ck/heap.kk:50:15`: ``no overload of `meld` `` | 暗黙引数 `?(<)` が文法で必須の通常引数になるため |
| `syaiful6/yaml.kk` | 3 | 1 | 8s | `yaml/basic.kk:82:50`: ``no overload of `show` `` | 型別名 `anchor-map` を展開せず `list/show` が合わないため |

表のパスは各ライブラリまたは依存ディレクトリの先頭からの相対である。
`koka-community/std` と `koka-lang/koka` では、[ADR 0060](../adr/0060-grammar-gaps-found-by-the-library-trial.md)（`docs/specifications.md` 315-316 行）が対応した `std/time/timezone.kk` などの構文では止まらず、表の箇所まで進んだ。

## 考察

### 標準ライブラリの未解決と最上位 `val` の解消

[ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) が対象とした標準ライブラリの `unresolved name` と `ValDecl` は、10 個のライブラリのすべてで解消した。
実際、埋め込んだ `std/core` や `std/num` などのソースが読み込まれ、以前は名前未解決で止まっていた `std/core` の関数や `ValDecl` の箇所を各ライブラリが通過している。
したがって、`A3` の確認項目である標準ライブラリの `unresolved name` と `ValDecl` の消滅は達成されたと判断できる。

### 残るエラーの分類と原因

残った 10 件のエラーは、原因ごとに四つの分類に整理できる。

第一は、型検査と多重定義解決の未対応範囲であり、5 件がこれに当たる。
`cladam/klap` の `remaining.map(string).join` では、引数 `string` を `atom` として即座に解決する（`languages/koka/src/typeck.rs` 2136 行）ため、`map` の引数型が定まる前に曖昧になる。
`koka-community/std` の `with-c-string(s, fn(p) ...)` では、無名関数引数を遅延検査する（`languages/koka/src/typeck.rs` 1895-1901 行）ため、本体の制約が選択前に効かず `ptr/with-c-string` と `cptr/with-c-string` の両方に合う。
`koka-community/html` では、`classcomponent("a", classes=classes)` の `classes=classes` を `args`（`languages/koka/src/typeck.rs` 1877-1880 行）が `?` 付きでないため位置引数とみなし、引数順がずれる。
`koka-community/reactives`（`alias subscriptions = list<(int, list<subscriptionx>)>`）と `syaiful6/yaml.kk`（`pub alias anchor-map = list<(string, yaml-value)>`）では、型検査器が型別名を展開しないため、それぞれ `f'.cancel` と `doc.anchor-map.show()` の型が合わない。

第二は、演算子名の暗黙の引数に関する文法上の隙間であり、2 件がこれに当たる。
`languages/koka/grammar/Koka.hpeg` 140 行の `ImplicitName` は `LowerRaw` だけを許すため、`Eric-Song-Nop/kokaine` の `?(==)` と `samosica/compkoka` の `?(<)` が `ParImplicit` ではなく `ParNormal` として読まれる。
その結果、前者は局所の `(==)` が束縛されずに導入済みの `(==)` と衝突し、後者は `meld(h1.tree, h2.tree)` で 3 番目の引数が欠けて候補無しになる。

第三は、モジュールの見出しの扱いであり、`HeikoRibberink/koka-hlib` と `HeikoRibberink/koka-ui` の 2 件がこれに当たる。
[ADR 0052](../adr/0052-module-qualified-symbols-and-import-resolution.md) は `module` の見出しから完全なモジュール名を決めるが、両ライブラリが参照する `hlib/ext/bytes.kk` と `hlib/ds/indexed.kk` は先頭に `module bytes` と `module indexed` のように短い見出しを書いているため、ディレクトリ付きの `import` と一致しない。

第四は、構文エラーであり、`koka-lang/koka` の `lib/std/time/ut1.kk` の 1 件がこれに当たる。
`ut1.kk` はすでに `docs/specifications.md` 217 行で埋め込み対象から除外している構文未対応ファイルである。

## 再現と残る問い

再現の環境と手順は次のとおりである。
対象のリポジトリ版は `f852b9fc0a21dc4a8d5ac80ba37ed32d650acf66` であり、`sh scripts/fetch-libpeghs.sh` で `libpeghs` `0.1.0-rc10` を配置したうえで、次のコマンドでビルドと検査を実行した。

```sh
CARGO_INCREMENTAL=0 cargo build --manifest-path languages/koka/Cargo.toml --release --locked
for f in /private/tmp/claude-501/s/969936789140/scratchpad/manifest/koka/*.files; do
  lib=$(basename "$f" .files)
  nice perl -e 'alarm 1800; exec @ARGV' languages/koka/target/release/mimoid-koka $(cat "$f") -o "$lib.o" --emit obj --no-opt
done
```

今回の検査では、各ライブラリの一覧で最初のエラーが出た時点で処理が終了する動作だけを観察した。
そのため、最初のエラーの先にあるファイル群で、別の `ValDecl` や `unresolved name`、あるいは残る `extern` の未定義が発生するかどうかは未確認である。
また、この調査で特定した型別名の展開、非暗黙の名前付き引数、`?(op)` 形式の `ImplicitName`、および短い `module` 見出しの解決は、いずれも [ADR 0058](../adr/0058-koka-standard-library-from-source-and-top-level-values.md) と [ADR 0061](../adr/0061-koka-type-directed-overloads-and-implicit-parameters.md) の後続課題として残る。

## 参考文献

- [P1] tett23/mimoid コミット `f852b9fc0a21dc4a8d5ac80ba37ed32d650acf66` の `languages/koka/src/typeck.rs`、`languages/koka/grammar/Koka.hpeg`、`docs/specifications.md`（2026-12-15 参照）
- [P2] [ADR 0052: 言語のフロントエンドで、記号をモジュールで修飾し、`import` と `open` を解決する](../adr/0052-module-qualified-symbols-and-import-resolution.md)（2026-12-15 参照）
- [P3] [ADR 0058: Koka の標準のライブラリを Koka のソースから下ろし、`extern` を mimoid の組み込みの演算に置き換え、最上位の `val` を下ろす](../adr/0058-koka-standard-library-from-source-and-top-level-values.md)（2026-12-15 参照）
- [P4] [ADR 0060: ライブラリの検査で見つかった文法の隙間を埋める](../adr/0060-grammar-gaps-found-by-the-library-trial.md)（2026-12-15 参照）
- [P5] [ADR 0061: Koka のフロントエンドで、型の検査により多重定義と暗黙の引数を選ぶ](../adr/0061-koka-type-directed-overloads-and-implicit-parameters.md)（2026-12-15 参照）
- [P6] [ADR 0065: Koka の `int`、`finally`、浮動小数点数の `show` を Koka の意味に合わせる](../adr/0065-koka-int-finally-and-float-show-match-koka.md)（2026-12-15 参照）
- [P7] [6 言語の人気ライブラリを用いたコンパイル検査](six-language-popular-library-compilation-trial.md)（2026-12-15 参照）
- [P8] 各ライブラリのソース一覧（`/private/tmp/claude-501/s/969936789140/scratchpad/manifest/koka/*.files`、2026-12-15 実行）
