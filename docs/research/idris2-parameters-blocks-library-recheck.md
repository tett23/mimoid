# Idris 2 の `parameters` の塊と決定の引数を入れた後のライブラリの検査

## 概要

[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) の受けいれ条件 `A3` のために、選んだ Idris 2 の 10 個のライブラリの検査を回し直した。
問いは、``unsupported declaration `ParamDecls` `` と、決定の引数（`| a`）を持つ `interface` の ``unsupported declaration `IfaceDecl` `` が、最初のエラーとして残るかである。
結果として、10 個のライブラリのどれでも、この二つは最初のエラーにならなかった。
ただし、10 個のどれもまだ通らず、最初のエラーはほかの下ろせない宣言、型の不一致、`%runElab` に移った。

## 方法

コンパイラは、`mimoid` のブランチ `impl/adr-0062` のコミット `b54cf46` を、`libpeghs` `0.1.0-rc10` で `cargo build --release` でビルドした `mimoid-idris2` である。
環境は aarch64-apple-darwin（macOS）である。
各ライブラリは、[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) の調査と同じ入力の一覧（ライブラリのファイルと、同じ言語の依存のファイル）を一度にコンパイルした。
コマンドは、ライブラリごとに `perl -e 'alarm 1800; exec @ARGV' mimoid-idris2 $(cat <lib>.files) -o /tmp/claude/i62_<lib>.o --emit obj --no-opt` である。
記録したのは、終了コードと、出力の最初のエラーの行である。

## 結果

10 個のライブラリは、どれも終了コード 1 で終わった。
時間の打ち切りは無かった。
最初のエラーは次の表のとおりである。

| ライブラリ | 終了コード | 最初のエラー | 前の最初のエラー |
| --- | --- | --- | --- |
| bgavran/TensorType | 1 | `Idris2-3c872b8/libs/contrib/Data/List/Alternating.idr:111:9`: ``unsupported declaration `Definition` `` | `IfaceDecl`（決定の引数） |
| buzden/deptycheck | 1 | `idris2-collection-utils-0ddea1f/src/Data/List/Map.idr:9:1`: ``unsupported declaration `RecordDecl` `` | 構文エラー |
| idris-community/idris2-tls | 1 | `Idris2-3c872b8/libs/contrib/Data/List/Alternating.idr:111:9`: ``unsupported declaration `Definition` `` | `IfaceDecl`（決定の引数） |
| stefan-hoeck/idris2-async | 1 | `Idris2-3c872b8/libs/linear/Data/Linear/Copies.idr:31:1`: ``unsupported declaration `Definition` `` | `ParamDecls` |
| stefan-hoeck/idris2-dom-mvc | 1 | `Idris2-3c872b8/libs/linear/Data/Linear/Copies.idr:31:1`: ``unsupported declaration `Definition` `` | `ParamDecls` |
| stefan-hoeck/idris2-dom | 1 | `idris2-elab-util-90a2363/src/Derive/Abs.idr:15:56`: ``type mismatch: expected `Name`, found `String` `` | `ParamDecls` |
| stefan-hoeck/idris2-elab-util | 1 | `prettier-666b4e6/src/Text/PrettyPrint/Bernardy/Core.idr:85:1`: ``unsupported declaration `RecordDecl` `` | `RecordDecl` |
| stefan-hoeck/idris2-hedgehog | 1 | `prettier-666b4e6/src/Text/PrettyPrint/Bernardy/Core.idr:85:1`: ``unsupported declaration `RecordDecl` `` | 構文エラー |
| stefan-hoeck/idris2-json | 1 | `idris2-enum-abce4da/src/Data/Enum.idr:16:1`: ``unsupported declaration `RecordDecl` `` | `ParamDecls` |
| stefan-hoeck/idris2-sop | 1 | `libs/idris2/stefan-hoeck_idris2-sop/src/Generics/Derive.idr:254:1`: ``unsupported declaration `RunElabDecl` `` | `ParamDecls` |

前の最初のエラーの列は、[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) の「調査した事項」の表から写した。
表の中のパスは、依存を展開したディレクトリ（`deps/idris2/`）か、ライブラリを展開したディレクトリからの相対である。

## 考察

`ParamDecls` と決定の引数の `IfaceDecl` は、どのライブラリの出力にも現れなかった。
出力の全体を `ParamDecls` と `ambiguous` で検索し、一致が無いことを確かめた。
したがって、`A3` の条件は満たされた。

新しい最初のエラーのうち `Definition` の 4 件は、演算子を左辺の中に置いた節（`(x :: xs) ++ ys = ...` と `[] ++ ys = ys`）である。
この形は、[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) が変えていない `clause_head_and_arity`（`languages/idris2/src/lower.rs`）が頭の名前を読めない節であり、[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) の範囲の外である。
`RecordDecl` の 4 件と、idris2-dom の型の不一致と、idris2-sop の `RunElabDecl` も、[ADR 0062](../adr/0062-idris2-parameters-blocks-and-determining-parameters.md) の範囲の外である。
deptycheck と idris2-hedgehog の最初のエラーが構文エラーから `RecordDecl` に変わった理由は、未確認である。
