# ADR 0306: Haskell の `Data.Semigroup` から `NonEmpty (..)` を公開しない

Status: accepted-pending {"depends":["docs/adr/0200-add-nonempty-and-foldable1.md"]}

## 文脈

[ADR 0200](0200-add-nonempty-and-foldable1.md) は、`NonEmpty (..)` を `Data.List.NonEmpty` と `Data.Semigroup` の両方から公開すると決めた。
実装で GHC と比べると、GHC の `Data.Semigroup` は `NonEmpty` を公開していなかった。

余分な公開は、GHC で通るプログラムを止める。
利用者のモジュールが `NonEmpty` を定義し、それを `Data.Semigroup` と並べて import すると、mimoid では名前が曖昧になる。

メンテナーの方針は、Haskell と同じ振る舞いに合わせることである。
この ADR は、0200 のこの部分だけを GHC に合わせて置き換える。

## 調査した事項

調査は 2026-12-24 に、macOS の aarch64 で行った。
mimoid は、0200 を実装した `133a818e` のソースからビルドしたものである。

### GHC の公開の一覧

`Data.Semigroup` の公開の一覧に、`NonEmpty` と `:|` は無い。

| GHC | 公開の一覧（`libraries/base/src/Data/Semigroup.hs`） |
| --- | --- |
| 9.10.3（タグ `ghc-9.10.3-release`） | 76 行から 102 行 |
| 9.14.1（タグ `ghc-9.14.1-release`） | 80 行から 106 行 |

二つの版の GHC で、次の 2 行だけの `A.hs` を `ghc -v0 -fno-code A.hs` に渡した。

```haskell
module A where
import Data.Semigroup (NonEmpty (..))
```

どちらの版も、次の誤りになった。

```text
A.hs:2:24: error: [GHC-61689]
    Module ‘Data.Semigroup’ does not export ‘NonEmpty(..)’.
```

`ghc --interactive` の `:browse Data.Semigroup` でも、`NonEmpty` が現れるのは `sconcat` の型の中だけだった。

### 止まるプログラム

`M.hs` に `data NonEmpty = Int :| Int` を定義し、次の `Main.hs` から使った。

```haskell
module Main (main) where
import Data.Semigroup
import M
f :: NonEmpty -> Int
f (a :| b) = a + b
main :: IO ()
main = print (f (1 :| 2))
```

| 処理系 | 結果 |
| --- | --- |
| GHC 9.10.3、9.14.1 | `3` を出力する |
| mimoid | `ambiguous type 'NonEmpty'` で止まる |

### 余分な公開を使うもの

手元の三つのリポジトリの `origin/main` を `git grep` で調べた。
`Data.Semigroup` からの `NonEmpty` に頼るコードは無かった。

| リポジトリ | `Data.Semigroup` の Haskell の import | `NonEmpty` の import 元 |
| --- | --- | --- |
| tett23/golem（`23860d7d5`） | 無い | 全て `Data.List.NonEmpty` |
| tett23/peg-hs（`b4d5179`） | 無い | 全て `Data.List.NonEmpty` |
| tett23/emet（`c17d24b`） | 無い | 使わない |

emet の `Data.Semigroup` という名前は、emet 自身の標準ライブラリのモジュールの別名である（`src/stdlib.rs:212`）。
Haskell のモジュールには関わらない。

## 実装すること

`Data.Semigroup` の公開の一覧から、`NonEmpty (..)` を除く。
`NonEmpty` と `:|` を公開する基本ライブラリのモジュールは、`Data.List.NonEmpty` だけにする。

`Data.Semigroup` の `HaskellInterface` の `data_types` にも、`NonEmpty` を入れない。

`sconcat` は、これまでどおり `Semigroup (..)` のメソッドとして公開する。
`sconcat` に渡す値を作るには、GHC と同じく `Data.List.NonEmpty` を import する。

[仕様](../specifications.md)の `Data.List.NonEmpty` の行から、`Data.Semigroup` の import で `NonEmpty` が見えるという記述を除く。

0200 のうち、次の三か所を置き換える。
本文は変えず、この ADR を採択するときに、ステータスの行へ関係を書く。

- 「`Data.Semigroup` が、`NonEmpty (..)` を公開する」と決めた部分。
- `NonEmpty` を入れる `data_types` に、`Data.Semigroup` を含めた部分。
- 境界の表の、二つのモジュールの両方から `NonEmpty (..)` を import して曖昧にならない、という行。

## 実装しないこと

- `Data.Semigroup` に足りない名前（`Min`、`Max`、`Arg` など）を足すこと。ほかの ADR が扱う。
- 0200 のほかの決定を変えること。型を `Prelude` のソースに置くことも変えない。

## 不変条件

- I1: `Data.Semigroup` を import しても、`NonEmpty` と `:|` は範囲に入らない。
- I2: `Data.Semigroup` の `HaskellInterface` の `data_types` に、`NonEmpty` は無い。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `import Data.Semigroup (NonEmpty (..))` | `does not export 'NonEmpty'` の誤り | I1 |
| `import qualified Data.Semigroup as S` で `S.:\|` を使う | 誤り | I1 |
| 「止まるプログラム」の二つのファイル | `3` | I1 |
| `Data.Semigroup` と `Data.List.NonEmpty (NonEmpty (..))` を import し、`sconcat ("a" :\| ["b"])` を表示する | `"ab"` | I1 |
| `Data.Semigroup` と `Data.List.NonEmpty` の `data_types` | `NonEmpty` は後者だけにある | I2 |

## 受けいれ条件

- A1: 不変条件の表の全ての入力が、期待のとおりになる。
- A2: 既存の試験が通る。

## テスト設計

`languages/haskell/tests/adr0200.rs` の `adr0200_i2_one_type` は、`S.NonEmpty` を使うので、次の試験に置き換える。
0200 の I2（`NonEmpty` の型は一つである）は、`Data.List.NonEmpty` の値を `Data.Semigroup` の `sconcat` に渡すことで確かめ続ける。

- `adr0306_i1_semigroup_does_not_bring_nonempty_into_scope`: 表の初めの四つを確かめる。
- `adr0306_i2_semigroup_interface_has_no_nonempty`: 二つのモジュールの `data_types` を比べる。

## トレードオフ

| 案 | 良い点 | 悪い点 |
| --- | --- | --- |
| 公開しない（この案） | GHC で通るプログラムが通り、GHC が拒む import を拒む | 0200 の一部を置き換える |
| 0200 のまま公開する | `sconcat` を使うときの import が一つ減る | 利用者の `NonEmpty` と衝突する。mimoid で書いたコードが GHC で通らない |

0200 の実装はまだ main に入っていないので、今除けば、この公開に頼るコードは生まれない。

## 参考文献

- [Data.Semigroup（base、GHC 9.10.3）](https://github.com/ghc/ghc/blob/ghc-9.10.3-release/libraries/base/src/Data/Semigroup.hs)
- [Data.Semigroup（base、GHC 9.14.1）](https://github.com/ghc/ghc/blob/ghc-9.14.1-release/libraries/base/src/Data/Semigroup.hs)
