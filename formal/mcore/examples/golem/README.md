# golem の `shortKagi` の証明

`Golem/Layout/NestedKagi.hs` は、[golem](https://github.com/tett23/golem) の `modules/golem-layout/src/Golem/Layout/NestedKagi.hs` を、コミット `56df71fb0528937faad0193baaf288c8b3b992ed` から一字も変えずに写したものである。
golem は MIT License で配布されている（Copyright (c) 2026 tett23）。

`NestedKagiSpec.lean` は関数 `shortKagi` の命題を、`NestedKagiProof.lean` はその証明を、`proofs.tsv` は両者と関数の対応を書く。
golem は `shortKagi` を引数の無い形で定義しているので、命題は、`shortKagi` が返す関数について述べる。
命題の文字は Lean の `Char` であり、Haskell の `Char` にあるサロゲート（U+D800 から U+DFFF）を含まない。

検査は、`shortKagi` を使う `Main.hs` を用意して、このディレクトリで次のように動かす。

```sh
mimoid-hs Main.hs Golem/Layout/NestedKagi.hs -o main \
  -XGHC2021 -XDeriveAnyClass -XDerivingStrategies -XLambdaCase -XOverloadedStrings \
  --proofs proofs.tsv --proof-check full
```

`languages/haskell/tests/adr0471_lean.rs` が、同じ手順を CI で動かす。
