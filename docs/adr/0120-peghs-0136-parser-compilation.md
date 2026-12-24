# ADR 0120: [peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md) に向けた生成パーサーと peg-runtime の MCOR コンパイル

Status: superseded [{"part":"`unsafeCoerce#` を恒等変換へ写像すること","by":["docs/adr/0253-give-unsafe-coerce-a-defined-meaning.md"],"kind":"replace"}]

## 文脈

[[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md) は、`peg-hs gen` が生成した Haskell パーサーと `peg-runtime` を `mimoid-hs --emit mcor` でコンパイルし、GHC の実行時システムに依存しない単一の MCOR を得る経路を定めた。この経路は `peg-hs/scripts/build-mimoid-parser.sh` から呼び出され、最終的には `Boundary.hpeg` や `Emet.hpeg` などの文法を MCOR へ変換して Emet へ組み込むことを目的とする。

しかし、現在の `mimoid` の Haskell フロントエンド（`languages/haskell/`）および共通 CLI（`languages/common/src/cli.rs`）は、`Peg.Runtime.Internal` が使う GHC 拡張構文、GHC 固有プリミティブモジュール、および公開関数 `peghs_parse_cbor_cst` を MCOR へエクスポートする境界を備えていない。そのため、`build-mimoid-parser.sh` は `mimoid-hs` の段階で構文エラーまたは未定義識別子エラーにより失敗する。

本 ADR は、`[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)` の受けいれ条件を満たすために `mimoid` 側で実装する構文拡張、プリミティブの既存 MCOR 演算（`MutArray`、`Bytes`、`MutRef`、`Scalar`）へのローワリング、および公開関数境界の設計を定める。

## 調査した事項

対象リポジトリの調査時点における実装を確認し、以下の一次事実を得た。確認対象は `mimoid` のワークツリー（`languages/haskell/`、`languages/common/src/cli.rs`、`crates/mimoid-ir/src/mcore.rs`）および `peg-hs`（`packages/peg-runtime/src/`、`scripts/build-mimoid-parser.sh`、`scripts/gen-entry-binding.sh`）である。

### Haskell 文法（`Haskell.hpeg`）とパーサーのギャップ

`Peg/Runtime/Internal.hs` は冒頭で `LambdaCase`、`MagicHash`、`RankNTypes`、`UnboxedSums`、`UnboxedTuples` を有効化している（`Peg/Runtime/Internal.hs:2-7`）。このうち `LambdaCase`（`Haskell.hpeg:254`、`infer.rs:1474-1481`、`lower.rs:1497-1502`）と、モジュールエクスポートおよびデータ宣言内の Haddock 行コメント（`Peg/Runtime/Internal.hs:39-138, 364-366, 386-399`、`Haskell.hpeg:342, 348`）は既存の文法と推論・ローワリングで処理できる。

一方、`MagicHash` に関する字句と演算子優先順位は未対応である。`Haskell.hpeg:356` の `IdChar <- [a-zA-Z0-9_']` には `#` が含まれないため、`Int#`、`State#`、`MutableArray#`、`enterWindow#`、`I#`、`W#`（`Peg/Runtime/Internal.hs:157, 403, 697, 1176`）が単一の識別子・コンストラクタとして読まれない。また、`Haskell.hpeg:399-401` の `IntTok` は末尾の `#` および `##` を受理しないため、`0#`、`0##`、`1##`（`Peg/Runtime/Internal.hs:1133, 1178, 1213`）をパースできない。さらに、`Haskell.hpeg:376` の `OpChar` には `#` が含まれるものの、`types.rs:275-318` の `standard_fixities` には `+#` や `*#` が未登録であり、既定の `infixl 9` として扱われる。

`UnboxedTuples`（`(# ... #)`）および `UnboxedSums`（`(# ... | ... #)`）は文法規則そのものが存在しない。`Peg/Runtime/Internal.hs:403, 417, 423, 434-436` は型宣言（`(# State# s, Int #)`、`(# (# Int#, a #) | (# #) | (# Int#, Text, Maybe Text #) #)`）、式、およびパターンマッチでこれらを使用するが、`Haskell.hpeg:197-200`（`TypeAtom`）、`Haskell.hpeg:257-263`（`LamPat`）、`Haskell.hpeg:286-292`（`BracketedExpr`）に対応する規則が無い。

全称型 `forall`（`RankNTypes`）は `Haskell.hpeg:184, 195` で構文受理され、`infer.rs:613-624` で `depth > 0` の束縛変数を `GHC.Exts.Any` へ置換する近似が実装されている。しかし、`Peg/Runtime/Internal.hs:502, 562, 578, 597` の `(forall s. ST s (store s))` のように量化変数 `s` が高階引数 `store s` に現れる場合、呼び出し側の未束縛型変数と `GHC.Exts.Any` の単一化が他の `runParser` 呼び出しと競合しないかの検証が未実施である。

### GHC プリミティブと標準ライブラリのギャップ

`languages/haskell/lib/` には、すでに一部の基盤モジュールが実装されている。`Control.Monad.ST`（`lib/Control/Monad/ST.hs:1-4`）、`Data.STRef`（`lib/Data/STRef.hs:1-23`）、`Unsafe.Coerce`（`lib/Unsafe/Coerce.hs:1-7`）、`Data.Text.Internal`（`lib/Data/Text/Internal.hs:1-70`）、`Data.Text.Array`（`lib/Data/Text/Array.hs:1-10`）、`Data.Text.Unsafe`（`lib/Data/Text/Unsafe.hs:1-20`）が存在し、`Peg/Runtime/Internal.hs:536, 585, 679, 697` や `Peg/Runtime/Input.hs:15` が要求する `unsafeShiftR`（`lib/Data/Bits.hs:34-36`）、`partition`・`sortOn`（`lib/Data/List.hs:27-33`）、`decodeUtf8'`・`decodeUtf8Lenient`・`validateUtf8Chunk`（`lib/Data/Text/Encoding.hs:25-48`）も実装済みである。なお、`Peg/Runtime/Cbor/Direct.hs:489, 696` は `ByteArray` を使うが、`build-mimoid-parser.sh:52` でコンパイル対象から除外されている。

これに対し、`GHC.ST` と `GHC.Exts` のプリミティブ群は大きく不足している。`lib/GHC/ST.hs` は存在せず、`program.rs:17-144` の `BASE_LIBRARY` にも登録されていない。`Control/Monad/ST/Unsafe.hs:10` では `newtype ST s a = ST (IO a)` として定義されているが、`Peg/Runtime/Internal.hs:158, 420-421, 508, 603` は `GHC.ST (ST (..))` をインポートし、`ST` を `State# s -> (# State# s, a #)` として構築・分解する。

また、`lib/GHC/Exts.hs:2-31` は `Any`、`IsList`、`build`、`augment`、`inline` のみを提供しており、`Peg/Runtime/Internal.hs:157` がインポートする以下の型とプリミティブ演算がすべて未定義である。

| 分類 | `Peg/Runtime/Internal.hs:157` の要求要素 | `mimoid` 側の現状 |
| --- | --- | --- |
| 型・値構成子 | `Int#`, `Word#`, `State#`, `MutableArray#`, `MutableByteArray#`, `SmallMutableArray#`, `Int (I#)`, `Word (W#)` | `Int` と `Word` はあるが `#` 構成子と unboxed 型が未定義 |
| スカラー演算 | `+#`, `*#`, `and#`, `or#`, `not#`, `eqWord#`, `uncheckedShiftL#`, `word32ToWord#`, `wordToWord32#` | `PrimOp::Add`, `Mul`, `BitAnd`, `BitOr`, `BitNot`, `Eq`, `Shl` は `lower.rs:451-481` に存在 |
| 配列演算 | `newArray#`, `readArray#`, `writeArray#`, `copyMutableArray#`, `sizeofMutableArray#`, `newSmallArray#`, `readSmallArray#`, `writeSmallArray#` | `PrimOp::ArrayNew`, `ArrayLen`, `ArrayGet`, `ArraySet`（`mcore.rs:82-85`）が存在。範囲コピーは未定義 |
| バイト列演算 | `newByteArray#`, `readWord32Array#`, `writeWord32Array#`, `copyMutableByteArray#`, `setByteArray#` | `PrimOp::BytesNew`, `BytesLen`, `BytesGet`, `BytesSet`（`mcore.rs:86-89`）が存在。Word32 単位・コピー・埋め込みは未定義 |
| 型強制 | `unsafeCoerce#` | `prim'unsafeCoerce`（`lower.rs:446`, `Unsafe/Coerce.hs:4`）が存在 |

### `PegHsEntry.hs` と MCOR 公開関数境界のギャップ

`scripts/gen-entry-binding.sh:27-35` が生成する `PegHsEntry.hs` は、`peghs_parse_cbor_cst :: ByteString -> (Int, ByteString)` をエクスポートし、定義本体はポイントフリー形式（`peghs_parse_cbor_cst = parseCborCst G.parseSyntaxRecover G.nameOfSyntaxKind`）である。`build-mimoid-parser.sh:59` は `Gen.hs PegHsEntry.hs <runtime...>` の順で `mimoid-hs --emit mcor` に渡す。

現在の `mimoid` には公開関数境界に関して 3 つのギャップがある。第一に、`lower.rs:681-683` の `push_fn` はすべてのトップレベル関数を `is_pub = true` とし、`lower.rs:714-721` の `top_sym` はユーザーモジュールの全エクスポート関数を非修飾名にするため、`Gen.hs` の `parseSyntaxRecover` 等も公開シンボルとして露出する。第二に、`languages/common/src/cli.rs:530` には MCOR の公開関数名を指定する `--export` オプションが無く、`program.rs:275` も `i == 0` のモジュールだけをエントリとみなす。第三に、`lower.rs:2299-2305` では引数の数 `arity` を構文上のパターン数から決めるため、ポイントフリー定義の `peghs_parse_cbor_cst` は引数 0 個でクロージャを返す関数になり、外部から直接 1 引数で呼ぶ ABI と一致しない。

## 実装すること

### 1. `Haskell.hpeg` と演算子優先順位の拡張

`languages/haskell/grammar/Haskell.hpeg` に `MagicHash`、`UnboxedTuples`、`UnboxedSums` の構文を追加する。具体的には、`IdChar`（`Haskell.hpeg:356`）へ `#` を追加し、`IntTok`（`Haskell.hpeg:399-401`）が末尾の `'#' '#'?` を受理するようにする。ただし、中置演算子 `+#` や式末尾の `#)` と曖昧にならないよう、`TypeAtom`、`BracketedExpr`、`LamPat` に `UnboxedTuples`（`(#` ... `#)`）と `UnboxedSums`（`(#` ... `|` ... `#)`）の規則を優先配置し、閉じ区切り `#)` の前に空白を許すことで演算子との衝突を防ぐ。

あわせて、`types.rs:275-318` の `standard_fixities` に `GHC.Exts` の unboxed 演算子（`+#`: 6 左結合、`-#`: 6 左結合、`*#`: 7 左結合）を登録する。また、`infer.rs` で `TypeExpr` 内の `RankNTypes`（`(forall s. ST s (store s))`）が `Any` へ単相化された際も、`runParser` および `runParserRecover`・`runSyntaxRecover` の複数回の呼び出し間で型衝突が起きないよう、`forall` 束縛変数の置換スコープまたは単一化規則を調整する。

### 2. `UnboxedTuples` / `UnboxedSums` のローワリング

`UnboxedTuples`（要素数 $N \ge 0$）と `UnboxedSums`（選択肢数 $K \ge 2$）は、推論器（`infer.rs`）およびローワリング（`lower.rs`）において標準の直積型および直和型のコンストラクタ（例: `_UTuple0`, `_UTuple2`, ..., `_USum3_0`, `_USum3_1`, `_USum3_2` 等）として一様に扱う。Unboxed 表現の物理的なレジスタ展開はバックエンドの最適化に委ね、フロントエンド IR 上では既存の `MakeCon` / `Case` へ変換する。

### 3. `GHC.ST` と `GHC.Exts` の実装と既存プリミティブへの写像

`languages/haskell/lib/GHC/ST.hs` を新設して `program.rs` の `BASE_LIBRARY` に登録し、`Control.Monad.ST.Unsafe` と `ST s a` の表現を統一する。`State# s` は `World`（`()` またはスカラーダミー値）の幽霊型ラッパーとして表現し、`ST s a` は `newtype ST s a = ST (State# s -> (# State# s, a #))` とする。既存の `Control.Monad.ST.Unsafe`、`Data.STRef`、`Data.Array.Unboxed` 等はこの `ST` 表現（または `unsafeIOToST` / `unsafeSTToIO` を介した `World` 渡し）と整合させる。

`languages/haskell/lib/GHC/Exts.hs` および `lower.rs` の `prim'` 組み込み（`prim_arity` / `binop` / `unop` / `runtime_funcs`）を拡張し、`Peg/Runtime/Internal.hs:157` の型・プリミティブ演算をすべて既存の MCOR `PrimOp`（`MutRef`、`MutArray`、`Bytes`、`Scalar`）へ写像する。

- `Int#` / `Word#` と `Int (I#)` / `Word (W#)`: `Scalar`（64-bit 整数）として表現し、`I#`・`W#` は単なるボックス/アンボックス用の値構成子（または `newtype` 同等の変換）とする。`+#`, `-#`, `*#`, `and#`, `or#`, `not#`, `eqWord#`, `uncheckedShiftL#`, `word32ToWord#`, `wordToWord32#` は `PrimOp::Add`, `Sub`, `Mul`, `BitAnd`, `BitOr`, `BitXor`（`not#` は `xor (-1)`）、`Eq`, `Shl` および 32-bit マスク（`and 0xffffffff`）へ写像する。
- `MutableArray# s a` と `SmallMutableArray# s a`: いずれも `MutArray`（`PrimOp::ArrayNew`, `ArrayLen`, `ArrayGet`, `ArraySet`）へ写像する。`copyMutableArray#` は `ArrayGet` と `ArraySet` を用いたループヘルパ関数（`State# s` を引き継ぐ `ST` プリミティブ）として実装する。
- `MutableByteArray# s`: `Bytes`（`PrimOp::BytesNew`, `BytesGet`, `BytesSet`）へ写像する。`newByteArray#` は `BytesNew`、`setByteArray#` と `copyMutableByteArray#` は `BytesGet` / `BytesSet` のループヘルパで実装する。`readWord32Array#` と `writeWord32Array#` は、インデックス `i * 4` からリトルエンディアンで 4 バイトを読み書きする（`BytesGet` / `BytesSet` とシフト・ビット演算の合成）ヘルパとして実装する。
- `unsafeCoerce#`: 既存の `prim'unsafeCoerce` と同じく恒等変換へ写像する。

### 4. `PegHsEntry.hs` の公開関数境界と `--export` オプション

`languages/common/src/cli.rs` および `languages/haskell/` に `--export <name>` オプション（複数指定可）を追加する。`--export` が指定された場合、`lower.rs` は指定されたシンボルだけを `is_pub = true` として出力し、それ以外のユーザー定義関数（`Gen.hs` の `parseSyntaxRecover` や `nameOfSyntaxKind` を含む）は `is_pub = false` とする。`--export` 未指定時は後方互換のため従来の挙動（全エクスポート関数を `is_pub = true`）を保つ。

さらに、`peghs_parse_cbor_cst :: ByteString -> (Int, ByteString)` がポイントフリー定義（`arity == 0`）であっても、MCOR の公開関数として 1 引数で呼び出し可能になるよう、型シグネチャまたは推論された型のアリティに基づいて自動イータ展開（1 引数ラッパー生成）を行う。この公開関数は、C/Rust 側からの呼び出し境界として引数のサンク強制（`force`）および戻り値タプル・`ByteString` フィールドの正規形評価（要素を `force` したコンストラクタ返却）を保証する。

## 実装しないこと

- MCOR バックエンド（`crates/mimoid-ir/src/mcore.rs` の `PrimOp` や `mimoid-native`、`mimoid-wasm` 等）への新規 `PrimOp` 追加は行わない。`copyMutableArray#` や `readWord32Array#` 等の複合操作はすべて既存の `MutArray`・`Bytes`・`Scalar` プリミティブ上のヘルパ関数としてフロントエンド側で展開する。
- `Peg/Runtime/Cbor/Direct.hs` が使用する `GHC.ForeignPtr`、`Foreign.Ptr`、`Foreign.Storable`、`GHC.IO` 等はサポートしない。`build-mimoid-parser.sh:52` が既に同ファイルを除外しており、`Peg.Runtime.Entry` は `Peg.Runtime.Cbor` を使用する。
- 厳密な高ランク多相（`RankNTypes`）の一般化やインライン展開プラグマ（`{-# INLINE ... #-}`）の最適化解釈は実装しない。既存の方針（`Any` 近似およびプラグマのコメント扱い）を維持し、必要最小限の単一化修正にとどめる。
- `peg-hs` 側に `mimoid` 専用の `peg-runtime` 複製を作ることはしない（`[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)` の方針どおり、`peg-runtime` は単一に保つ）。

## 型とデータ構造

`GHC.ST` および `GHC.Exts` に追加する主要な型・表現の対応は以下のとおりである。

```haskell
-- languages/haskell/lib/GHC/ST.hs
newtype ST s a = ST (State# s -> (# State# s, a #))

-- languages/haskell/lib/GHC/Exts.hs
data Int#                    -- lowers to Scalar (i64)
data Word#                   -- lowers to Scalar (i64, bit-masked where 32/64-bit semantics apply)
data State# s                -- erased / dummy Scalar or Unit token
data MutableArray# s a       -- lowers to MutArray
data SmallMutableArray# s a  -- lowers to MutArray
data MutableByteArray# s     -- lowers to Bytes
data Int = I# Int#
data Word = W# Word#
```

`UnboxedTuples` および `UnboxedSums` の型・データ構成子は、`infer.rs` / `lower.rs` 内で以下の内部名で登録し、通常のタプル（`lower.rs:161-170`）と同様に `CtorRegistry` へ登録する。

```text
UnboxedTuple(n): _UTuple<n>  (n = 0, 2, 3, ...)  -- tag = ctor_hash("_UTuple<n>")
UnboxedSum(k, i): _USum<k>_<i> (k >= 2, 0 <= i < k) -- tag = ctor_hash("_USum<k>_<i>")
```

CLI オプションの拡張（`languages/common/src/cli.rs`）は以下の構文をとる。

```text
--export <symbol>   (repeatable; when given, only listed symbols get is_pub = true in MCOR)
```

## 不変条件

- `I1`: `Haskell.hpeg` は `Peg/Runtime/Internal.hs` および `peg-hs gen` が生成するパーサー（`Boundary.hpeg`、`Emet.hpeg`）を構文エラーなく解析できる。
- `I2`: `GHC.Exts` の `MutableArray#`・`SmallMutableArray#`・`MutableByteArray#` 演算および `GHC.ST` を用いたプログラムを `mimoid-hs` でコンパイルし実行した結果は、GHC でコンパイルして実行した結果と一致する。
- `I3`: `--export <name>` を指定して `mimoid-hs --emit mcor` を実行したとき、生成される MCOR 内で `is_pub == true` となるユーザー定義関数は指定した `<name>` のみに一致し、その引数の数は推論された関数型のアリティと一致する。
- `I4`: `peg-hs/scripts/build-mimoid-parser.sh` で `Boundary.hpeg` および `Emet.hpeg` から生成した MCOR の `peghs_parse_cbor_cst` を実行したとき、返却されるコード（0, 1, 2）と CBOR バイト列は、同じ入力に対する `libpeghs`（`PEGHS_CBOR_CST`）および GHC 版 `parseCborCst` と完全に一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `Peg/Runtime/Internal.hs` と `Emet.hpeg` 生成パーサー | 構文エラー 0 件で CST 生成 | I1 |
| 空文字、ゼロサイズ配列、`0#`, `0##`, `(# #)` | パースおよび実行結果が GHC と一致 | I1, I2 |
| `readWord32Array#` / `writeWord32Array#` / `copyMutableByteArray#` の境界（オフセット 0、末尾、オーバーラップなしコピー） | ビットマスクとエンディアンを含め GHC と一致 | I2 |
| `--export peghs_parse_cbor_cst` 指定でポイントフリー関数をコンパイル | `is_pub == true` が `peghs_parse_cbor_cst` のみ、パラメータ数 1 | I3 |
| `Boundary.hpeg` / `Emet.hpeg` に対する空入力・正常入力・構文エラー入力・不正 UTF-8 入力 | 戻り値コード (0/1/2) と CBOR バイト列が `libpeghs` と一致 | I4 |

## 受けいれ条件

- `A1`: `mimoid-hs` が `Peg/Runtime/Internal.hs` を含む `peg-runtime` 全対象モジュール（`Cbor/Direct.hs` 除く）および `Emet.hpeg` 生成パーサーをエラーなく MCOR へコンパイルできる。
- `A2`: `tests/` に追加した `adr0120_i1_*`〜`adr0120_i3_*` の自動テストがすべて通過する。
- `A3`: `peg-hs/scripts/build-mimoid-parser.sh` を用いて `Boundary.hpeg` および `Emet.hpeg` の MCOR を生成し、ホストランナー経由で `peghs_parse_cbor_cst` を実行した結果が `libpeghs` の出力と一致する（`I4`）。

## テスト設計

- `adr0120_i1_parse_peg_runtime_internal`: `Peg/Runtime/Internal.hs` に相当する `MagicHash`、`UnboxedTuples`、`UnboxedSums`、`LambdaCase`、`RankNTypes`、Haddock コメントを含む Haskell ソースが `parse_module` でエラーなくパースできることを検証する。
- `adr0120_i2_ghc_exts_arrays_and_st`: `GHC.ST (ST (..))`、`MutableArray#`、`SmallMutableArray#`、`MutableByteArray#`（`readWord32Array#` / `writeWord32Array#` / `setByteArray#` / `copyMutableByteArray#`）、`word32ToWord#`・`uncheckedShiftL#`・`and#`・`or#`・`not#`・`eqWord#`、`unsafeCoerce#` を使うプログラムをコンパイル・実行し、期待値を検証する。
- `adr0120_i3_export_flag_and_pointfree_wrapper`: 複数モジュールで複数関数をエクスポートし、かつエントリ関数をポイントフリーで定義した入力に `--export peghs_parse_cbor_cst` を指定して `FrontendCoreModule`（MCOR）を生成し、`is_pub == true` の関数が `peghs_parse_cbor_cst` のみであり、引数数が 1 であることを検証する。
- `A3`（手動および結合検証）: `cargo build --release -p mimoid-hs` でビルドしたバイナリを `MIMOID_HS` に指定し、`peg-hs` リポジトリで `scripts/build-mimoid-parser.sh` を `Boundary.hpeg`（`%syntax` 付き確認用または対応文法）および `Emet.hpeg` に対して実行し、生成された MCOR を `mimoid` ランナーで呼び出して `peg-hs parse --interpret --no-ast --format cbor` の出力とバイト一致することを確かめる。

## トレードオフ

`copyMutableArray#`、`copyMutableByteArray#`、`setByteArray#`、`readWord32Array#`、`writeWord32Array#` を新規 `PrimOp` として追加せず、既存の `MutArray`・`Bytes`・`Scalar` 上のループおよびバイト合成ヘルパとして実装する方式を選んだ。これにより、MCOR 仕様と 7 つのバックエンド（ネイティブ・WASM 等）への変更を不要にし、実装範囲を `languages/haskell/` に閉じ込められる。一方で、1 バイトずつの読み書きによる 32-bit ワード操作やコピーは GHC の単一命令・`memcpy` より低速になる可能性があるため、`[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)` の計測段階（`A3`）でボトルネックとなった場合は、別途 `PrimOp` 追加を後続 ADR で検討する。

また、`ST s a` を `State# s` ベースの表現へ統一し `RankNTypes` の `forall` を `Any` 近似で扱う設計は、型推論器の大幅な書き換えを避けつつ既存の `STRef`・`IO` 基盤を再利用する現実的な選択である。型安全性の厳密な検査は `peg-hs` 側の GHC ビルドで担保されるため、`mimoid` 側は実行意味論の一致を優先する。

## 参考文献

- [[peg-hs ADR 0136](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md): 生成したパーサーを mimoid でコンパイルする経路を置く](https://github.com/tett23/peg-hs/blob/main/docs/adr/0136-compile-generated-parsers-with-mimoid.md)
- [peg-hs scripts/build-mimoid-parser.sh](https://github.com/tett23/peg-hs/blob/main/scripts/build-mimoid-parser.sh)
- [peg-hs scripts/gen-entry-binding.sh](https://github.com/tett23/peg-hs/blob/main/scripts/gen-entry-binding.sh)
- `mimoid` `docs/adr/0049-haskell-base-library-for-peg-runtime.md`（Haskell 基盤ライブラリと `prim'` 組み込み）
- `mimoid` `docs/adr/0101-bound-native-stack-usage-for-generated-parsers.md`（生成パーサーのスタック消費抑制）
