# ADR 0082: OCaml のタプル要素 as パターン、基数や接尾辞付き整数定数、値再帰 let rec を下ろす

Status: accepted

## 文脈

[ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md) の後に実施した 10 ライブラリの再検査で、構文解析、定数変換、局所束縛の三つの個所で OCaml ライブラリが停止している。
第一に、`markup-1.0.3/src/html_parser.ml`、`markup-1.0.3/src/html_writer.ml`、`httpun-ws-0.2.0/lib/parse.ml` がタプルパターンの要素内に `as` を書く（`({element_name = \`HTML, n} as e, _, _)` や `AU.Fail(0 as consumed, _, _)`）が、現行文法 `PatTupleElem` が `as` を受理せず構文エラーになる。
第二に、`stdlib/int.ml`（46 から 114 行目）や `stdlib/bytes.ml` が使う `0x5555_5555_5555_5555L` のような 16 進、8 進、2 進、または `l` や `L` や `n` の接尾辞付き整数定数を、`lower_constant` の `clean.parse::<i64>()` が読めない。
第三に、`ocsigen_lwt/src/core/lwt_sequence.ml`（38 行目）などの `let rec seq = { next = seq; prev = seq }` に代表される非関数の再帰値束縛と関数および値の混在した `let rec` が、現在 `lower_local_let_in` で循環構築として下ろされないため `unresolved name \`seq\`` になる。

## 調査した事項

`languages/ocaml/grammar/OCaml.hpeg`（547 から 564 行目）では、`Pattern` の最上位に `Pattern K<'as'> ValIdent` がある一方、`PatTuple` の各要素 `PatTupleElem` は `LabelTok Sp SimplePattern`、`Tilde LP ... RP`、`Tilde Lid`、`PatCons` のみを許す。
そのため `(a as b, c)` の先頭要素を `PatCons` として読んだ後、`as` を消費できず `Comma` の位置で構文エラーを起こす。
一方で `(1, 2 as x)` は OCaml の演算子優先順位（`as` は `,` より弱い）に従い `(1, 2) as x` と解釈する必要があるため、後続が `Comma` である位置に限り要素内の `as` を許さなければならない。
なお `camlworks_dream` の全 323 ファイルを `--dump-cst` で個別走査した結果、構文エラーで失敗したファイルは上記の 3 ファイルのみであることを確認した。

`languages/ocaml/grammar/OCaml.hpeg`（895 行目）の `IntLit` 字句規則はすでに `0x`/`0X`、`0o`/`0O`、`0b`/`0B` の基数接頭辞と `[g-zG-Z]?` 接尾辞を受理する。
しかし `languages/ocaml/src/lower.rs` の `lower_constant`（3862 行目以降）は `_` を除いた文字列に `clean.parse::<i64>()` をそのまま呼ぶため、すべての非 10 進表記と接尾辞付きリテラルで失敗する。

`languages/ocaml/src/lower.rs` の `lower_local_let_in`（2867 行目以降）は、束縛を関数束縛 `fn_defs` と非関数束縛 `val_defs` に振り分けるが、`!fn_defs.is_empty()` の分岐で早期リターンし `val_defs` を生成 IR から欠落させる実装になっている。
また `let rec` フラグが付いていても `val_defs` を `FrontendExpr::let_rec` に渡さず逐次の `Let` として下ろすため、`lwt_sequence.ml`（38 行目）や `lwt.ml`（1066 行目）の自己参照値で右辺内の自己名が未解決になる。
なお `languages/common/src/ir.rs`（183 から 198 行目）と MCore は [ADR 0019](0019-general-letrec-and-updatable-thunks.md) により `CycleMode::Blackhole` 付きの `FrontendExpr::let_rec` をすでに備えている。

## 実装すること

### タプル要素内の `as` パターン

`languages/ocaml/grammar/OCaml.hpeg` の `PatTupleElem` に、コンマ直前で閉じる要素内 `as` パターンの規則 `PatCons (K<'as'> ValIdent)+ &Comma` を追加する。
先読み `&Comma`（`Comma DotDot` の直前も対象とする）を条件にすることで、最後の要素にある `(1, 2 as x)` は従来の `Pattern K<'as'> ValIdent` が引き取り、タプル全体の別名 `(1, 2) as x` として解析する優先順位を保つ。
`languages/ocaml/src/lower.rs` の `lower_pat_tuple` および要素パターン下ろしでは、新たに生成される要素側 `as` ノードを再帰的にパターン構築と変数束縛へ展開する。

### 基数接頭辞や接尾辞付き整数定数

`languages/ocaml/src/lower.rs` の `lower_constant` で `IntLit` を解析する際、先頭の符号と基数接頭辞（`0x`/`0X`、16 進、`0o`/`0O`、8 進、`0b`/`0B`、2 進、接頭辞無し、10 進）および末尾の型接尾辞（`l`、`L`、`n`）を切り分ける。
`_` を取り除いた数字列を該当基数で 64 ビット符号なし整数として読み込み、接尾辞が `l`（32 ビット整数）のときは下位 32 ビットを `i32` として符号拡張した `i64` 値へ丸める。
接尾辞が無し、`L`、`n` のときは 2 の補数表現として `i64` へ変換し（符号反転は `wrapping_neg`）、不正な文字が残るか桁が 64 ビット範囲から完全に溢れる場合のみ従来のエラーを返す。
これにより `0x8000_0000_0000_0000L` や `0x5555_5555_5555_5555L`、`0xffff_ffffl`（`-1`）が OCaml と同じビット表現で定数化される。

### 値再帰 `let rec` と関数および値の混在した `let rec`

`languages/ocaml/src/lower.rs` の `lower_local_let_in` およびトップレベル相互再帰束縛の扱いを見直し、次の二点を直す。
第一に、`let rec` または通常の `let ... and ...` に関数束縛 `fn_defs` と値束縛 `val_defs` が混在するとき、`fn_defs` の処理後に `val_defs` を捨てずに同一束縛群の一部として下ろす。
第二に、`rec` 指定の束縛群に `val_defs` が含まれる場合、先に全束縛名の変数を束縛環境とスコープへ登録したうえで右辺を下ろし、`FrontendExpr::let_rec` に `CycleMode::Blackhole` を指定して渡す。
関数束縛だけから成る `let rec` は既存どおり再帰関数束縛として下ろし、既存の末尾再帰最適化やテストの動作を壊さない。
トップレベル（`LetDecl`）に同様の再帰値束縛が現れた場合も同じ循環束縛規則で下ろせるようにする。

## 実装しないこと

- パターン以外の式位置における演算子優先順位全般の再設計。
- パターン内部のオプショナルラベルやレコードフィールド内部の無制約な `as` 拡張のうち、OCaml 5.5.2 の文法が許さない形。
- `CycleMode::Blackhole` による自己参照評価において、値が構築子やラムダに包まれない即時循環定義（例えば `let rec x = x + 1`）を許可すること（実行時にブラックホール例外または未定義となる既存仕様に従う）。

## 不変条件

- `I1`: `PatTupleElem` 内の `p as x` は要素の後にコンマが続く位置で構文解析に成功して `x` を束縛し、最後の要素位置の `(a, b as x)` はタプル全体の別名 `(a, b) as x` として解釈する。
- `I2`: `html_parser.ml`、`html_writer.ml`、`httpun-ws-0.2.0/lib/parse.ml` 相当のタプル要素 `as` パターンは構文解析（`--dump-cst`）を終了コード 0 で通る。
- `I3`: `0x`/`0X`、`0o`/`0O`、`0b`/`0B` の各基数および `l`/`L`/`n` 接尾辞付き整数定数は OCaml と同じビット値に下ろされ、`0xffff_ffffl` は `-1` になる。
- `I4`: `let rec a = 1 :: b and b = 2 :: a` や双方向レコード `let rec s = { next = s; prev = s }` のような再帰値束縛が未解決エラーにならず下ろせて実行できる。
- `I5`: `let rec` に関数束縛と値束縛が混在する `let rec cell = Some f and f x = x + 1` が値束縛を落とさず下ろせて実行できる。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `match (10, 20) with (x as y, z) -> x + y + z` と `match (1, 2) with (a, b as t) -> fst t + snd t` | `40` と `3` | `I1` |
| `({element_name = \`HTML, n} as e, _, _)`、`((ns, name') as name, attrs)`、`Fail (0 as consumed, _, _)` を含む入力 | `--dump-cst` が終了コード 0 | `I2` |
| `0xff + 0o10 + 0b101`、`0x5555_5555_5555_5555L`、`0xffff_ffffl` | `268`、同じ 64 ビット定数、`-1` | `I3` |
| `let rec seq = { next = seq; prev = seq } in seq.next == seq` と `let rec a = 1 :: b and b = 2 :: a in List.hd (List.tl a)` | `true` と `2` | `I4` |
| `let rec v = Some f and f x = x + 1 in match v with Some g -> g 41 \| None -> 0` | `42` | `I5` |

## 受けいれ条件

- `A1`: 境界の表の各行のテストがネイティブと Wasm の両方で通る（`I2` の構文検査を含む）。
- `A2`: `common` と `ocaml` の既存テストおよび `cargo clippy --all-targets -- -D warnings` がエラー無く通る。
- `A3`: 選定済み 10 ライブラリの `.lenient.files` を再実行し、`camlworks_dream` の 3 構文エラーおよび `ocsigen_lwt/src/core/lwt_sequence.ml:38` の `unresolved name seq` が解消されたことを確認して結果を記録する。

## テスト設計

`languages/ocaml/tests/adr0082.rs` を作成し、`adr0082_i1_...` から `adr0082_i5_...` のテストを先に書いて失敗することを確認してから実装する。
`I1`、`I3`、`I4`、`I5` はネイティブと Wasm の両方で実行結果を確かめる。
`I2` は `--dump-cst` で構文木を出力し終了コード 0 を確かめる。

## トレードオフ

`PatTupleElem` に `&Comma` の先読み付きで `as` を許す方式は、既存の `Pattern` 最上位の `as` 規則を変えずに済むため、パターンの曖昧性や左再帰を増やさずに済む。
一方、`as` が `PatGen` の外側にも複数回連なる変則的な要素別名を確実に受けるため、`(K<'as'> ValIdent)+` と反復を許すが、タプル要素以外の箇所で不正な構文を許さないよう `&Comma` による境界を厳密に保つ。

## 参考文献

- [ADR 0019](0019-general-letrec-and-updatable-thunks.md)
- [ADR 0064](0064-ocaml-standard-library-from-source-and-local-opens.md)
- [languages/ocaml/grammar/OCaml.hpeg](../../languages/ocaml/grammar/OCaml.hpeg)
- [languages/ocaml/src/lower.rs](../../languages/ocaml/src/lower.rs)
- [languages/common/src/ir.rs](../../languages/common/src/ir.rs)
