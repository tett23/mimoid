# ADR 0126: 静的 UTF-8 Text リテラルと ByteString.Builder の一括コピー最適化

Status: accepted-pending

## 文脈

`Emet` パーサーを `mimoid` でコンパイルしたベンチマークでは、JSON と CBOR の出力段が 4 KB 入力時に全体時間の 44.2%（2,427 ms / 5,489 ms）、20 KB 入力時に 59.1%（14,978 ms / 25,327 ms）を占めている。また、`decodeInput`（UTF-8 検証）単体でも GHC `-O2` 比で 122 倍から 668 倍遅い。

この出力段の遅さは、`OverloadedStrings` で書かれた文字列リテラルや `Data.Text.pack` が実行時に毎回 `[Char]` リストを経由して 1 バイトずつ `Text` を組み立てている点と、`Data.ByteString.Internal.copyBytes` および `Data.ByteString.Builder` が 1 バイト単位のループと 2 パスの木走査を行っている点に起因する。

本 ADR は、静的文字列リテラルのコンパイル時 UTF-8 `Text` 化、`copyBytes` の一括メモリコピー化、および `ByteString.Builder` の単一バッファ直書き化を定める。

## 調査した事項

`languages/haskell/lib/Data/Text.hs:43-44` の `pack` は `fromUtf8Bytes (P.foldr encodeChar [] s)` を実行する。`languages/haskell/lib/Data/ByteString/Internal.hs:56-62` の `fromBytes` は `[Int]` の長さを走査で求めた後、`pokeAll` により 1 バイトずつ `pokeByte`（`prim'bytesSet`）を呼び出す。そのため、`"type"` や `"rule"` といった定数リテラルであっても、呼び出しのたびにリスト構築、UTF-8 符号化、およびバイト単位の書き込みが発生する。

`languages/haskell/lib/Data/ByteString/Internal.hs:43-54` の `copyBytes` は、`copyLoop` で `k` を 1 ずつ減らしながら `unsafeIndex`（`prim'bytesGet`）と `pokeByte`（`prim'bytesSet`）を反復する。このループは `Data/Text/Encoding.hs:23` の `encodeUtf8` や `Data/ByteString/Builder.hs:103` の `BBytes` 出力から高頻度で呼ばれる。

`languages/haskell/lib/Data/ByteString/Builder.hs:52-109` の `toLazyByteString` は、`BAppend` で木を構築した後、`calcLen`（52-71 行）で全体を走査して合計長を計算し、確保したバッファに対して `writeChunks`（84-104 行）で再び木を走査しながら `S.pokeByte` と `writeBE`（73-82 行）および `S.copyBytes` を実行する。

## 実装すること

1. **文字列リテラルのコンパイル時静的 UTF-8 `Text` 化**:
   - `OverloadedStrings` の `fromString` 適用先が `Data.Text.Text` であり、引数がコンパイル時定数の文字列リテラルである場合、`pack` と `[Char]` を経由せず、UTF-8 符号化済みバイト列（静的 `ByteString` リテラル）を保持する `Text` 定数へ直接ローワリングする。
   - 同一内容の静的 `Text` 定数はモジュール内で共有し、実行時の再確保をなくす。
2. **`copyBytes` および `encodeUtf8` の一括コピー化**:
   - `PrimOp::BytesCopy`（または既存のバイトコピー機構、後続の [ADR 0128](0128-native-word32-array-and-bulk-copy-primops.md) と共通化可）を用い、`Data.ByteString.Internal.copyBytes` をネイティブの `memcpy`（範囲重複時は `memmove`）相当の一括コピーへ置き換える。
   - `Data.Text.Encoding.encodeUtf8` のスライスなし判定（`off == 0 && len == B.length a`）を維持しつつ、スライス時のコピーも一括コピーで行う。
3. **`Data.ByteString.Builder` の単一バッファ直書き最適化**:
   - `BAppend` 木を 2 回走査して `[Builder]` リストの中間アロケーションを作る `calcLen` / `writeChunks` 方式を改め、動的拡張可能な単一出力バッファ（またはチャンクバッファへの直接追記）へ 1 パスで書き出す実装、または中間リスト割り当てを伴わない直接再帰走査と一括コピーの組み合わせへ置き換える。
   - `writeBE`（16/32/64 ビットビッグエンディアン書き込み）も 1 バイトずつのループではなく固定長シフトと直接書き込みに展開する。

## 実装しないこと

- 任意の動的 `String`（実行時に生成された `[Char]`）に対する UTF-8 表現の全面置き換え（既存の `pack` 経路は動的入力向けに維持する）。
- `Data.Text` の内部表現（UTF-8 `ByteString` + `off` + `len`）自体の変更。

## 型とデータ構造

静的 `Text` リテラル表現のため、Haskell フロントエンドのローワリングで `IsString` 解決時に `Data.Text.fromString`（または `Data.Text.pack`）へ渡る `StrLit(s)` を検出し、UTF-8 バイト列定数を生成するプリミティブ（例: `prim'bytesLit` または `FrontendExpr::StrLit` からの静的 `Bytes` 構築）を用いる。

`Data.ByteString.Internal.copyBytes` のシグネチャは既存の `ByteString -> Int -> ByteString -> Int -> Int -> IO ()` を維持し、内部実装を 1 バイトループから一括コピー呼び出しへ差し替える。

## 不変条件

- I1: 文字列リテラルから生成された `Text` 値（空文字列 `""`、ASCII `"type"`、非 ASCII UTF-8 `"あいう😀"`）の `encodeUtf8` 結果が、従来の `pack` 経路とバイト単位で完全に一致する。
- I2: `copyBytes dst to src from n` において、`n == 0` のとき `dst` は変更されず、`n > 0` のとき `dst[to .. to+n]` がコピー前の `src[from .. from+n]` と一致する。
- I3: `Data.ByteString.Builder.toLazyByteString` は、`word8`、`word16BE`、`word32BE`、`word64BE`、`byteString`、`mappend` の任意の組み合わせについて、従来実装と同一のバイト列を返す。
- I4: `OverloadedStrings` で記述された `Text` 定数を複数回評価しても、実行時に `[Char]` リストや `encodeChar` が実行されない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `"" :: Text` | 長さ 0 の `Text` を返し `encodeUtf8` が空バイト列になる | I1, I4 |
| `"日本語🚀" :: Text` | UTF-8 バイト列が `[230,151,165,230,156,172,232,170,158,240,159,154,128]` になる | I1, I4 |
| `copyBytes dst 2 src 1 0` | コピー長 0 で `dst` が変化しない | I2 |
| `copyBytes dst 0 src 0 (length src)` | ちょうど収まる範囲を全量コピーする | I2 |
| `toLazyByteString (word32BE 0x01020304 <> byteString "ab")` | `[1, 2, 3, 4, 97, 98]` を返す | I3 |

## 受けいれ条件

- A1: `Data.Text`、`Data.Text.Encoding`、`Data.ByteString.Internal`、`Data.ByteString.Builder` に関する既存テストおよび `peg-hs` の CBOR 出力一致テストがすべてパスする。
- A2: `Emet` パーサーの 4 KB および 20 KB 入力において、JSON / CBOR 出力段の実行時間が変更前と比べて有意に短縮される。
- A3: `I1` から `I4` を検証する単体テストが追加され、すべてパスする。

## テスト設計

`languages/haskell/tests/` に以下のテストを追加する。

- `adr0126_i1_i4_static_text_literal_utf8`: 空文字列、ASCII、サロゲート境界外のマルチバイト文字を含む `OverloadedStrings` リテラルを `encodeUtf8` で検証し、静的バイト列化後に `encodeChar` が呼ばれないことを IR 検査で確認する。
- `adr0126_i2_copy_bytes_boundaries`: 長さ 0、先頭・末尾境界、ちょうど収まる長さの `copyBytes` が正しくコピーされることを検証する。
- `adr0126_i3_builder_cbor_primitives`: `word8`、`word16BE`、`word32BE`、`word64BE`、`byteString`、深い `BAppend` 木の `toLazyByteString` 出力が仕様どおりであることを検証する。

## トレードオフ

静的 `Text` リテラル化は `OverloadedStrings` の解決先に依存するため、`Data.Text.pack "..."` のような明示呼び出しもあわせて定数畳み込み対象にしないと最適化漏れが生じる。そのため、`IsString.fromString` と `Data.Text.pack` の両方でリテラル引数を検出する。

また、`Builder` の単一バッファ直書き化は 1 パスで済む反面、初期容量の見積もりが小さすぎると再確保（`realloc` 相当のコピー）が発生する。ただし、2 パス走査で `[Builder]` リストを毎回確保して `BAppend` を辿る現行コストに比べ、倍増戦略の単一バッファはアロケーション回数とキャッシュ局所性の双方で有利である。

## 参考文献

- `languages/haskell/lib/Data/Text.hs`（43-44 行）
- `languages/haskell/lib/Data/Text/Encoding.hs`（19-30 行）
- `languages/haskell/lib/Data/ByteString/Internal.hs`（43-62 行）
- `languages/haskell/lib/Data/ByteString/Builder.hs`（52-109 行）
- `peg-hs` `docs/research/2026-12-18-mimoid-parser-bottleneck.md`（優先度 4）
