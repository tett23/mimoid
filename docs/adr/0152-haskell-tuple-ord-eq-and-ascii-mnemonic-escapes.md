# ADR 0152: 4 要素以上タプルの `Eq` と `Ord` インスタンスおよび ASCII 制御名エスケープの追加

Status: accepted-pending

## 文脈

`tett23/emet` の `tett23/emet ADR 0118`（`peg-hs` コアパッケージの E2E 統合）の試作（`.worktrees/impl-adr-0118`、`emet` `8b5724f0700aa167b72863e9b7fbe541c43b6657`、内蔵 `mimoid` `624c92b920c21b3acbce1a47a64f9b80b14337a7`）を `tett23/peg-hs`（`15de52bed41babfc759814c6434820023634e05a`）の `peg-grammar` に適用したところ、二つのコンパイルエラーが顕在化した。
第一のエラーは、`packages/peg-grammar/src/Peg/Grammar/Labels.hs` の `visit` が 5 要素タプルを `Data.Set` の要素型に用いる際に発生する `no instance for 'Ord (Text, [(Int, Int)], Mode, CharSet, Text)'` である。
第二のエラーは、`packages/peg-grammar/src/Peg/Grammar/Assemble.hs` の文字リテラル `'\DEL'` に対して発生する `invalid Haskell escape sequence '\D'` である。

一方、[ADR 0100](0100-decode-unicode-decimal-escapes-in-unescape-string.md) は `unescape_haskell_string` で可変長 10 進、`x`、`o`、`\&`、および文字列ギャップを実装したが、当時の `Emet.hpeg` と生成コードで使われていなかった ASCII 制御名エスケープを明示的に範囲外とした。
また、`Prelude` のタプル型クラスインスタンスは 2 要素と 3 要素しか定義されていないため、4 要素以上のタプルをキーや要素として `Eq` または `Ord` に渡す Haskell 2010 準拠コードをコンパイルできない。

そこで本 ADR（ベースコミット `62d03302dff876ede46062a77f1f4e9089e2d7fb`）は、`languages/haskell/lib/Prelude.hs` と `languages/haskell/src/lower.rs` に 4 要素から 15 要素までのタプル `Eq` と `Ord` インスタンスおよび事前構築子登録を追加し、`languages/common/src/ir.rs` と `languages/haskell/grammar/Haskell.hpeg` に Haskell 2010 第 2.6 節の全 34 種の ASCII 制御名エスケープ復号を追加する設計を定める。

## 調査した事項

`tett23/mimoid`（`62d03302dff876ede46062a77f1f4e9089e2d7fb`）および `tett23/peg-hs`（`15de52bed41babfc759814c6434820023634e05a`）の実コードを確認した結果は次のとおりである。

### 1. 4 要素以上タプルの `Eq` と `Ord` および構築子登録

`tett23/peg-hs` の `packages/peg-grammar/src/Peg/Grammar/Labels.hs` は、327 行目で `type Visited = Set (Text, [(Int, Int)], Mode, CharSet, Text)` を定義している。
同ファイルの 514 行目から 518 行目の `visit` は、この 5 要素タプルを `key` として構築し、`S.member key` および `S.insert key` へ渡すため、`Ord`（およびスーパークラスの `Eq`）インスタンスを要求する。

これに対し、`languages/haskell/lib/Prelude.hs` の 792 行目から 808 行目には、次の 6 つのタプルインスタンスしか存在しない。

- 792 行目から 793 行目: `Eq (a, b)`
- 795 行目から 796 行目: `Ord (a, b)`
- 798 行目から 799 行目: `Show (a, b)`
- 801 行目から 802 行目: `Eq (a, b, c)`
- 804 行目から 805 行目: `Ord (a, b, c)`
- 807 行目から 808 行目: `Show (a, b, c)`

また、型推論と型表現にタプルのアリティ上限があるかを調べたところ、`languages/haskell/src/types.rs` の 41 行目から 51 行目（`tuple_con` および `tuple`）ならびに `languages/haskell/src/infer.rs` の 910 行目から 924 行目、1621 行目から 1628 行目、および 2185 行目から 2196 行目には固定長の上限が存在しない。
さらに、`languages/haskell/grammar/Haskell.hpeg` の 331 行目から 337 行目（`TupleSection` と `TupleSlot`）にもアリティ上限はない。

一方、`languages/haskell/src/lower.rs` の 648 行目から 651 行目（`register_ctors`）は `for n in 2..=4` の範囲だけを事前登録しており、676 行目から 685 行目（`tuple_ctor`）は `2`、`3`、`4` に固定タグ `105`、`106`、`107` を、それ以上に `ctor_hash(&name)` を割り当てる。
`languages/haskell/src/lower.rs` の 1927 行目から 1931 行目（`build_con`）は `*n > 4` のタプル構築時に `self.out.ctors.register_fixed(name.clone(), tag, *n)` を呼ぶが、構築を伴わずパターン一致または `force_return`（397 行目から 417 行目）だけで 5 要素以上のタプルを扱う経路では事前登録が不足するおそれがある。
したがって、`infer.rs` の変更は不要だが、`Prelude.hs` へのインスタンス追加と併せて `lower.rs` の `register_ctors` を `2..=15` へ揃える必要がある。

### 2. ASCII 制御名エスケープと字句規則

`tett23/peg-hs` の `packages/peg-grammar/src/Peg/Grammar/Assemble.hs` の 158 行目は、`T.any (\c -> c < ' ' || c == '\DEL') v` によって制御文字を検査している。
このほかにも、`packages/peg-codegen/test/Fuzz.hs` の 212 行目が `'\DEL'` を、`packages/peg-cli/test/Main.hs` の 1180 行目が `"\SOH"` を用いている。

これに対し、`languages/common/src/ir.rs` の 613 行目から 659 行目（`unescape_haskell_string`）は、`n`、`r`、`t`、`a`、`b`、`f`、`v`、`\`、`"`、`'`、`&`、空白ギャップ、10 進、`x`、および `o` のみを処理している。
650 行目から 652 行目の `Some(other)` 分岐は未対応の文字を `format!("invalid Haskell escape sequence '\\{other}'")` として拒否するため、`'\DEL'` は `invalid Haskell escape sequence '\D'` で失敗する。
`languages/haskell/src/lower.rs` の 1144 行目（`str_lit_text`）と 4321 行目（`parse_hs_char`）はどちらも `unescape_haskell_string` を呼ぶため、文字列リテラルと文字リテラルの双方がこの欠落の影響を受ける。

なお、`languages/common/src/ir.rs` の 663 行目から 685 行目の `parse_char_literal` は `languages/haskell/src/` から参照されていない。
さらに、`languages/haskell/grammar/Haskell.hpeg` の字句規則を確認したところ、448 行目と 450 行目は次の定義になっている。

- 448 行目: `CharTok <- '\'' ( '\\' ( [abfnrtv\\"'&] / 'x' HexDigit+ / 'o' OctDigit+ / [0-9]+ / [A-Z]+ ) / !['\\\n] . ) '\''`
- 450 行目: `StrTok <- '"' ( '\\' ( [ \t\r\n]+ '\\' / [abfnrtv\\"'&] / 'x' HexDigit+ / 'o' OctDigit+ / [0-9]+ / . ) / !["\n] . )* '"' '#'?`

`StrTok` はバックスラッシュ直後に `.` のフォールバックを持つため `"\DC1"` から `"\DC4"` を含む全 34 種の制御名エスケープを字句として通過させる。
しかし、`CharTok` の `[A-Z]+` 分岐は数字を含まないため、`'\DEL'` や `'\SOH'` は字句を通過しても `'\DC1'`、`'\DC2'`、`'\DC3'`、`'\DC4'` は字句解析の段階で拒否される。

## 実装すること

### 1. 4 要素から 15 要素タプルの `Eq` と `Ord` インスタンス追加

`languages/haskell/lib/Prelude.hs` の 808 行目（`Show (a, b, c)` の直後）に、Haskell 2010 Language Report 第 6.1.4 節が最低限求める上限に合わせ、4 要素から 15 要素までのボックス化タプルに対する `Eq` インスタンスと `Ord` インスタンスを追加する。
`Eq` は既存 `Eq (a, b, c)`（801 行目から 802 行目）と同じく全要素の `==` を `&&` で左から順に結合する。
`Ord` は既存 `Ord (a, b, c)`（804 行目から 805 行目）と同じく左端から順に `compare` を入れ子の `case` 式で評価し、最初の非 `EQ` 結果を返す短絡的な辞書順比較とする。

### 2. `register_ctors` のタプル事前登録範囲拡張

`languages/haskell/src/lower.rs` の 648 行目（`register_ctors`）のループ範囲を `for n in 2..=4` から `for n in 2..=15` へ変更する。
`tuple_ctor`（676 行目から 685 行目）のタグ割り当て（`2 => 105`、`3 => 106`、`4 => 107`、それ以上は `ctor_hash(&name)`）は変更せず、既存構築子のタグ互換を維持する。

### 3. 全 34 種の ASCII 制御名エスケープ復号

`languages/common/src/ir.rs` の `unescape_haskell_string`（613 行目から 659 行目）に、Haskell 2010 Language Report 第 2.6 節の `ascii` 生成規則が定める全 34 種の ASCII 制御名エスケープ（大文字のみ）を追加する。
対象と対応する符号位置は次の表のとおりである。

| 制御名 | 符号位置 | 10 進 | 制御名 | 符号位置 | 10 進 |
| --- | --- | --- | --- | --- | --- |
| `NUL` | `U+0000` | 0 | `DC1` | `U+0011` | 17 |
| `SOH` | `U+0001` | 1 | `DC2` | `U+0012` | 18 |
| `STX` | `U+0002` | 2 | `DC3` | `U+0013` | 19 |
| `ETX` | `U+0003` | 3 | `DC4` | `U+0014` | 20 |
| `EOT` | `U+0004` | 4 | `NAK` | `U+0015` | 21 |
| `ENQ` | `U+0005` | 5 | `SYN` | `U+0016` | 22 |
| `ACK` | `U+0006` | 6 | `ETB` | `U+0017` | 23 |
| `BEL` | `U+0007` | 7 | `CAN` | `U+0018` | 24 |
| `BS` | `U+0008` | 8 | `EM` | `U+0019` | 25 |
| `HT` | `U+0009` | 9 | `SUB` | `U+001A` | 26 |
| `LF` | `U+000A` | 10 | `ESC` | `U+001B` | 27 |
| `VT` | `U+000B` | 11 | `FS` | `U+001C` | 28 |
| `FF` | `U+000C` | 12 | `GS` | `U+001D` | 29 |
| `CR` | `U+000D` | 13 | `RS` | `U+001E` | 30 |
| `SO` | `U+000E` | 14 | `US` | `U+001F` | 31 |
| `SI` | `U+000F` | 15 | `SP` | `U+0020` | 32 |
| `DLE` | `U+0010` | 16 | `DEL` | `U+007F` | 127 |

既存の `\&` 空エスケープ、単一文字エスケープ、文字列ギャップ、および可変長数値エスケープの振る舞いは [ADR 0100](0100-decode-unicode-decimal-escapes-in-unescape-string.md) のとおり変更しない。
また、未定義の制御名または小文字の入力（例: `\del`、`\SX`、`\DC5`）は従来どおり `"invalid Haskell escape sequence '\\{other}'"` で始まる `Err` を返す。

### 4. `Haskell.hpeg` の `CharTok` 規則更新

`languages/haskell/grammar/Haskell.hpeg` の 448 行目の `CharTok` にある `[A-Z]+` を `( 'DC' [1-4] / [A-Z]+ )` に変更する。
これにより、`'\DC1'`、`'\DC2'`、`'\DC3'`、`'\DC4'` を含む全 34 種の ASCII 制御名文字リテラルが字句規則を通過し、`parse_hs_char` 経由で `unescape_haskell_string` により復号される。
不正な大文字連続（例: `'\FOO'`）は字句通過後に `unescape_haskell_string` が `Err` を返す。

## 実装しないこと

- 4 要素以上タプルに対する `Show`、`Read`、`Bounded`、`Semigroup`、`Monoid`、`Ix`、および `Eq`/`Ord` の 16 要素から 62 要素までの追加は、今回の `peg-hs` 統合に不要であるため本 ADR の範囲外とする。
- Haskell 2010 第 2.6 節のキャレット記法（`\^@` から `\^_` まで）は、今回の `peg-hs` で使用が確認されなかったため本 ADR の範囲外とする。
- 非 Haskell 言語向けの `unescape_string` および未使用の `parse_char_literal`（`languages/common/src/ir.rs:663-685`）の変更は行わない。
- `languages/haskell/src/infer.rs` の型推論および `languages/haskell/src/types.rs` のタプル型表現は上限を持たないため変更しない。
- `tuple_ctor` の既存 2 要素から 4 要素までの固定タグ（`105`、`106`、`107`）は変更しない。

## アルゴリズム

`unescape_haskell_string` は、バックスラッシュ `\` を検出して次の一文字 `first` を読んだとき、既存の単一文字エスケープ（`n`、`r`、`t`、`a`、`b`、`f`、`v`、`\`、`"`、`'`、`&`）、空白ギャップ、および数値エスケープ（`'0'..='9'`、`'x'`、`'o'`）に一致しなかった場合、`first` を含む残りの文字列スライス `rest` に対して ASCII 制御名テーブルを最長一致で照合する。
具体的には、`rest` に対して 3 文字の制御名（`NUL`、`SOH`、`STX`、`ETX`、`EOT`、`ENQ`、`ACK`、`BEL`、`DLE`、`DC1`、`DC2`、`DC3`、`DC4`、`NAK`、`SYN`、`ETB`、`CAN`、`SUB`、`ESC`、`DEL`）を先に照合し、次に 2 文字の制御名（`BS`、`HT`、`LF`、`VT`、`FF`、`CR`、`SO`、`SI`、`EM`、`FS`、`GS`、`RS`、`US`、`SP`）を照合する。

この順序により、接頭辞が重なる `SOH` と `SO` では `"\SOH"` が必ず `SOH`（`U+0001`）として復号され、`"\SOX"` や `"\SO\&H"` は `SO`（`U+000E`）と後続リテラルとして復号される。
また、`DC1` から `DC4` の直後に数字が続く場合（例: `"\DC12"`）は、`DC1`（`U+0011`）と文字 `'2'` に分解される。
テーブルのいずれにも一致しない場合は、`first` を使って `Err(format!("invalid Haskell escape sequence '\\{first}'"))` を返す。

残りのスライスから制御名に一致した文字数だけ `chars` イテレータを進める実装にすることで、追加のヒープ確保を避けつつ、マルチバイト UTF-8 文字が直後に続く場合（例: `"\SOHあ"`）でも文字境界を壊さない。
照合は静的配列に対する固定回数の先頭比較であるため、1 エスケープあたり `O(1)` 時間で完了する。

## 型とデータ構造

`languages/common/src/ir.rs` に置く ASCII 制御名テーブルの定義は次の形とする。

```rust
const HASKELL_ASCII_ESCAPES: &[(&str, char)] = &[
    // 3 文字の制御名（SOH を SO より先に照合する）
    ("NUL", '\u{00}'),
    ("SOH", '\u{01}'),
    ("STX", '\u{02}'),
    ("ETX", '\u{03}'),
    ("EOT", '\u{04}'),
    ("ENQ", '\u{05}'),
    ("ACK", '\u{06}'),
    ("BEL", '\u{07}'),
    ("DLE", '\u{10}'),
    ("DC1", '\u{11}'),
    ("DC2", '\u{12}'),
    ("DC3", '\u{13}'),
    ("DC4", '\u{14}'),
    ("NAK", '\u{15}'),
    ("SYN", '\u{16}'),
    ("ETB", '\u{17}'),
    ("CAN", '\u{18}'),
    ("SUB", '\u{1A}'),
    ("ESC", '\u{1B}'),
    ("DEL", '\u{7F}'),
    // 2 文字の制御名
    ("BS", '\u{08}'),
    ("HT", '\u{09}'),
    ("LF", '\u{0A}'),
    ("VT", '\u{0B}'),
    ("FF", '\u{0C}'),
    ("CR", '\u{0D}'),
    ("SO", '\u{0E}'),
    ("SI", '\u{0F}'),
    ("EM", '\u{19}'),
    ("FS", '\u{1C}'),
    ("GS", '\u{1D}'),
    ("RS", '\u{1E}'),
    ("US", '\u{1F}'),
    ("SP", '\u{20}'),
];
```

`unescape_haskell_string` の公開シグネチャ（`pub fn unescape_haskell_string(inner: &str) -> Result<String, String>`）および `Prelude` の公開関数とクラスシグネチャは変更しない。

## 不変条件

- I1: 要素型が `Eq` を満たす 4 要素から 15 要素までのタプル `t1`、`t2` について、`t1 == t2` は全要素が等しいときにのみ `True` を返し、`t1 /= t2` は `not (t1 == t2)` に一致する。
- I2: 要素型が `Ord` を満たす 4 要素から 15 要素までのタプル `t1`、`t2` について、`compare t1 t2` は左端要素からの辞書順比較結果（`LT`、`EQ`、`GT`）を返し、先に非 `EQ` が決まった場合は後続要素を評価しない。
- I3: `register_ctors` は `_Tuple2` から `_Tuple15` までを事前登録し、`_Tuple2`、`_Tuple3`、`_Tuple4` のタグはそれぞれ `105`、`106`、`107` のままで変わらない。
- I4: `unescape_haskell_string` は Haskell 2010 第 2.6 節の全 34 種の ASCII 制御名エスケープを対応する単一文字へ復号し、接頭辞が重なる組では最長一致（`\SOH` は `SOH`）を行い、後続文字（`\&` やマルチバイト UTF-8 を含む）を消費しない。
- I5: `unescape_haskell_string` は未定義の制御名、不完全な制御名、および小文字の制御名に対して `"invalid Haskell escape sequence"` で始まる `Err` を返し、既存の `unescape_string` は変化しない。
- I6: `Haskell.hpeg` の `CharTok` を経由する `parse_hs_char` は、`'\DEL'`、`'\SOH'`、`'\SO'`、および `'\DC1'` から `'\DC4'` を含む全 34 種の ASCII 制御名文字リテラルを対応する符号位置（`i64`）へ復号する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `(1, 2, 3, 4) == (1, 2, 3, 4)` および `(1, 2, 3, 4) == (1, 2, 3, 5)` | 前者は `True`、後者は `False` | I1 |
| 15 要素タプル `t1 == t2`（末尾要素のみ異なる） | `False` | I1 |
| `compare (1, 2, 3, 4, 5) (1, 2, 3, 4, 6)` および `compare (1, 2, 3, 4, undefined) (1, 2, 3, 5, undefined)` | どちらも `LT`（後者は `undefined` を評価しない） | I2 |
| `Data.Set` の要素型に 5 要素タプル `(Text, [(Int, Int)], Mode, CharSet, Text)` を用いて `member` と `insert` を実行 | コンパイルが通り、重複なしに検索できる | I1, I2, I3 |
| 15 要素タプルを `force_return` またはパターン一致のみで使用 | `_Tuple15` が事前登録され正常に降下できる | I3 |
| `unescape_haskell_string` に全 34 種の `\NAME` を順に渡す | それぞれ表の符号位置の 1 文字に復号される | I4 |
| `"\SOH"`、`"\SOX"`、`"\SO\&H"`、`"\SOHあ"`、`"\DC12"` | 順に `"\u{01}"`、`"\u{0e}X"`、`"\u{0e}H"`、`"\u{01}あ"`、`"\u{11}2"` | I4 |
| `"\del"`、`"\SX"`、`"\DC"`、`"\DC5"`、`"\D"` | すべて `"invalid Haskell escape sequence"` で始まる `Err` | I5 |
| `'\DEL'`、`'\SOH'`、`'\SO'`、`'\DC1'`、`'\DC4'`、`'\SP'`、`'\NUL'` | 順に `127`、`1`、`14`、`17`、`20`、`32`、`0` | I4, I6 |

## 受けいれ条件

- A1: `mimoid` ルート、`languages/common`、および `languages/haskell`（`mimoid-hs`）の各ワークスペースで `cargo test --locked --all-targets` が通過する。
- A2: `tett23/peg-hs` の `Labels.hs:327,514-518` を模した 5 要素タプルの `Set` 操作と、`Assemble.hs:158` の `'\DEL'` を含む文字リテラル検査が、`mimoid-hs` でエラーなくコンパイルおよび実行できる。
- A3: 全 34 種の ASCII 制御名エスケープと 4 要素から 15 要素までのタプル `Eq`/`Ord` が、境界表の全ケースで期待値と一致する。

## テスト設計

- `languages/common/src/ir.rs` に単体テスト `adr0152_i4_decode_all_34_ascii_mnemonic_escapes` と `adr0152_i5_reject_invalid_and_lowercase_ascii_escapes` を追加し、全 34 種の復号、`\SOH` 対 `\SO` の最長一致、`\SO\&H`、`\DC12`、マルチバイト後続 `\SOHあ`、および不正入力（`\del`、`\SX`、`\DC`、`\DC5`、`\D`）の拒否を検証する。
- `languages/haskell/tests/adr0152.rs` に次の統合テストを追加する。
  - `adr0152_i1_i2_i3_tuple_eq_ord_4_to_15`: 4 要素から 15 要素までの全アリティで `Eq`、`Ord`、および 4 要素以上の短絡比較（非 `EQ` 以降の `undefined` 非評価）を検証する。
  - `adr0152_i1_i2_i3_a2_labels_5tuple_set`: `Data.Set` の要素型に 5 要素タプルを用いた `member` と `insert` が `Labels.hs:327,514-518` 相当のコードで動作することを検証する。
  - `adr0152_i3_register_ctors_preserves_2_to_4_tags`: `_Tuple2` から `_Tuple4` の固定タグ互換と `_Tuple5` から `_Tuple15` の事前登録を検証する。
  - `adr0152_i4_i6_a2_char_and_string_ascii_mnemonic_escapes`: `'\DEL'`、`'\SOH'`、`'\SO'`、`'\DC1'` から `'\DC4'`、`'\SP'`、`'\NUL'` の文字リテラルと文字列リテラル、`Assemble.hs:158` 相当の制御文字検査を検証する。
  - `adr0152_i5_invalid_ascii_escape_rejected_in_haskell`: `'\del'` や `"\DC5"` が降下エラーになることを検証する。

## トレードオフ

タプルの `Eq` と `Ord` を `infer.rs` の組み込み導出ロジックで任意アリティ対応する案もあるが、クラス辞書生成の特別分岐が増えて単純性を損なう。
`Prelude.hs` へ 4 要素から 15 要素のインスタンスを明示的に追加する案は、ソースコード行数がわずかに増えるものの、Haskell 2010 第 6.1.4 節の標準範囲をカバーし、既存の型推論と辞書渡しを一切変更せずに済む。

ASCII 制御名エスケープの照合を `CharTok` で 34 個すべてのリテラル分岐に列挙する案もあるが、文法ファイルが肥大化し、将来の診断メッセージも「構文エラー」と「不正エスケープ」に分かれる。
`CharTok` では最小限の `( 'DC' [1-4] / [A-Z]+ )` だけを受理し、厳密な妥当性検証を `unescape_haskell_string` の単一箇所へ集約する案は、エラー形式の一貫性と変更面積の小ささを両立できる。

## 参考文献

- [ADR 0100](0100-decode-unicode-decimal-escapes-in-unescape-string.md)
- `tett23/mimoid` `62d03302dff876ede46062a77f1f4e9089e2d7fb`: `languages/haskell/lib/Prelude.hs:792-808`、`languages/haskell/src/lower.rs:397-417,648-651,676-685,1144,1927-1931,4321`、`languages/haskell/src/types.rs:41-51`、`languages/haskell/src/infer.rs:910-924,1621-1628,2185-2196`、`languages/haskell/grammar/Haskell.hpeg:331-337,448-450`、`languages/common/src/ir.rs:613-685`
- `tett23/peg-hs` `15de52bed41babfc759814c6434820023634e05a`: `packages/peg-grammar/src/Peg/Grammar/Labels.hs:327,514-518`、`packages/peg-grammar/src/Peg/Grammar/Assemble.hs:158`、`packages/peg-codegen/test/Fuzz.hs:212`、`packages/peg-cli/test/Main.hs:1180`
- `tett23/emet ADR 0118`、`tett23/emet ADR 0123`
- Haskell 2010 Language Report, Section 2.6 Character and String Literals
- Haskell 2010 Language Report, Section 6.1.4 Tuples
