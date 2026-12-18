# ADR 0121: unescape_string の Unicode 10 進数エスケープ対応と Builder / IO 末尾再帰によるスタック消費削減

Status: accepted-pending

## 文脈

`tett23/emet` の [ADR 0071 調査報告](https://github.com/tett23/emet/blob/main/docs/research/2026-12-17-adr0071-mimoid-parser-findings.md)（および `emet` ローカル作業ツリー `.worktrees/impl-adr-0071`）において、`peg-hs` が生成した `Emet.mcor`（329 規則・2.4 MB）を `mimoid` でコンパイル・実行した際、次の 2 つのブロッカーが確認されている。

1. `languages/common/src/ir.rs:450` の `unescape_string` が 10 進数文字エスケープ（`\969` 等）を `full.parse::<u8>()` で解析するため、255 を超える Unicode 文字（`'ω'` `U+03C9`）が無視されて空文字になり、`MultLit` 規則が誤一致する。
2. `emet-builtin-parser` スレッド（64 MiB スタック）でも、大きな入力の解析中に `SIGABRT`（スタックオーバーフロー）が発生する。

本 ADR は、`mimoid` 側のこれら 2 点を修正し、大規模な生成 Haskell パーサが現実的なスタック容量内で安全に動作するようにする。

## 調査した事項

- `languages/common/src/ir.rs:447-453`: `Some(d) if d.is_ascii_digit()` 分岐が最大 3 桁を取り出して `full.parse::<u8>()` を呼んでおり、`u8::MAX`（255）を超える `\969` 等がすべて黙って捨てられている。
- `languages/haskell/lib/Data/ByteString/Builder.hs:72-102`: `writeBE`（79 行目）および `writeChunks`（87–100 行目）が `IO` の `(>>)` 演算子で再帰呼び出しを繋いでいる（例: `S.pokeByte buf off x >> writeChunks buf off' rest`）。`mimoid-native` 自体は `SsaTerm::TailCall` をサポートしているが、`(>>)` の呼び出しを挟む再帰が末尾呼び出し位置として降下されない場合、CBOR 出力チャンク数に比例してネイティブスタックを消費する。

## 実装すること

1. **`unescape_string` の Unicode 10 進数エスケープ対応（`languages/common/src/ir.rs`）**:
   - 10 進数エスケープ列を `u32` として解析し、`char::from_u32(code)` が有効な Unicode スカラー値であればそのまま `out.push(ch)` する（Haskell 2010 の連続数字エスケープ規則に合わせ、先頭から有効な 10 進数文字を読み取る形を検討・明文化する）。
2. **`Data.ByteString.Builder` と深い再帰のスタック消費削減**:
   - `languages/haskell/lib/Data/ByteString/Builder.hs` の `writeBE` / `writeChunks` の `IO` 順次再帰を末尾位置または反復（`S.unsafeCreate` 内の非再帰書込み・末尾呼び出し）に整理し、チャンク数に比例するスタック積みを解消する。
   - あわせて、`CoreExpr` / `mSSA` 降下において `IO` の `(>>)` 連鎖や深い CST/ADT 破棄（Perceus drop）でスタックを深く消費する箇所を計測・特定し、スタック消費が入力サイズに対して線形に増えないようにする。

## 実装しないこと

- 任意サイズのヒープ割り当てスタック（segmented stacks / green threads）の導入。

## 不変条件

- I1: `unescape_string("\\969")` が `"\u{03c9}"`（`'ω'`）を返し、`0..=0x10FFFF`（サロゲート除く）の 10 進数エスケープが正しく復元される。
- I2: `Data.ByteString.Builder.toLazyByteString` で 100,000 個以上の `word8` / `byteString` チャンクを連結・書き出しても、既定スレッドスタック（2 MiB〜8 MiB）でスタックオーバーフローせずに正しいバイト列を返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `unescape_string("\\969")` | `"\u{03c9}"` を返す | I1 |
| `unescape_string("\\2331")` | `"\u{e9}1"` を返す（既存互換） | I1 |
| 100,000 チャンクの `BAppend` ツリーを `toLazyByteString` | 既定スタックで溢れず完了する | I2 |

## 受けいれ条件

- A1: `languages/common` および `languages/haskell` のテスト（`adr0121` テストを含む）がすべて通過し、`Emet.mcor` 再検証のブロッカーが解消される。

## テスト設計

`languages/common/src/ir.rs` の単体テストに `\969` 等の非 ASCII 10 進エスケープテストを追加し、`languages/haskell/tests/adr0121.rs` に大規模 `Builder` 連結・書き出しおよび深いパーサ再帰のスタック安全性テストを実装する。

## トレードオフ

`Builder` の内部実装を非再帰／末尾呼び出し化することで、既存の 2 分木 `BAppend` 構造による $O(1)$ 結合を保ったまま、`toLazyByteString` 時のスタック使用量を $O(1)$ 側へ抑えられる。

## 参考文献

- `tett23/emet` `docs/research/2026-12-17-adr0071-mimoid-parser-findings.md`
- [languages/common/src/ir.rs](../../languages/common/src/ir.rs#L428-L462)
- [languages/haskell/lib/Data/ByteString/Builder.hs](../../languages/haskell/lib/Data/ByteString/Builder.hs#L72-L106)
