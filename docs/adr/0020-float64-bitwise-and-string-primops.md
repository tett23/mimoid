# ADR 0020: IEEE-754 浮動小数点数（Float64）、ビット・符号なし演算、および文字列・文字プリミティブ

Status: accepted

## 文脈

[ADR 0019](0019-general-letrec-and-updatable-thunks.md) によって一般相互再帰と更新可能遅延サンクが実装されたが、Haskell（GHC）、Scala 3、OCaml 5、F# 8、Koka 3、および Idris 2 の公式テストスイートと OSS ライブラリを実行するには、数値演算・ビット操作・文字および文字列操作の基本プリミティブが依然として不足している。

これまでの調査では、GHC の数値試験（`arith001`、`arith005`、`arith006` 等）および Haskell OSS の 20 モジュールと Scala 3 の 21 ファイルが `Float` / `Double` 不在や `word2Int#`・`chr#` 等の未実装に阻まれ、Idris 2・OCaml・F#・Koka でも `Double`・64 ビット符号なし整数・ビットシフト・整数文字列変換・バイト添字の不足が実行不能の要因となっている。

本 ADR は、`mimoid` の全バックエンドが前提とする 64 ビット一様レジスタ表現と Perceus 参照カウントの安全性を保ったまま、`ValType::Float64`、`FloatLit`、ならびにビット演算・符号なし 64 ビット演算・IEEE-754 浮動小数点演算・文字列/文字プリミティブを追加する仕様を定める。

## 調査した事項

現行コードベースと先行 6 言語の調査文書を確認し、次の一次事実を確かめた。

- **`ValType` と `mcore-ir` のプリミティブ定義（[src/builtins.rs](../../src/builtins.rs)、[src/mcore.rs](../../src/mcore.rs)、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)）**：[src/builtins.rs](../../src/builtins.rs)（4–26 行）の `ValType` は `Scalar`、`HeapPtr`、`SmallInt`、`HostOpaque`、`Unknown` の 5 種のみであり、`Float64` を持たない。[src/mcore.rs](../../src/mcore.rs)（29–46 行）の `PrimOp` は整数四則・符号反転・符号付き比較・`Append`・`StrEq` の 14 種に限られる。[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs) では `FrontendExpr` がタグ `0..=25`、`PrimOp` タグが `0..=13`、`MCOR` v2 フラグがビット `0..=2` である。
- **ネイティブコード生成器の命令セット基盤（[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）**：[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)（202–226 行）は `udiv_reg`、`and_reg`、`orr_reg`、`eor_reg` を備える一方、可変長レジスタシフトとスカラー倍精度浮動小数点命令を持たない。[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)（163–225 行）も同様に `and_rr`、`or_rr`、`xor_rr` を持つが、SSE2 スカラー命令と符号なし除算・可変シフト命令を持たない。
- **先行言語試行での欠落項目（[公式テスト試行報告](../research/official-testsuite-compilation-trial.md)、[OSS ライブラリ試行報告](../research/oss-libraries-compilation-trial.md)）**：GHC `arith001`/`005`/`006`、Haskell OSS、Scala 3 OSS、および Idris 2 はいずれも IEEE-754 倍精度/単精度丸め、64 ビットビット演算・論理右シフト、符号なし除算・比較、`TAG_STRING` バイト長・バイト読み出し・コードポイントからの 1 文字文字列生成・部分文字列切り出し・整数 10 進文字列変換を必要としている。

## 実装すること

### 1. 非ボックス化 `Float64` 表現と `MCOR` v2 拡張（[src/builtins.rs](../../src/builtins.rs)、[src/frontend_ir.rs](../../crates/mimoid-ir/src/frontend_ir.rs)、[src/lib.rs](../../src/lib.rs)）

`Float64` 値および単精度丸め値を含む浮動小数点数は、既存のコンストラクタ・クロージャ・`TAG_THUNK` と追加コストなしで混在させるため、ヒープボックス化を行わず IEEE-754 倍精度 64 ビット列（`f64::to_bits()`）をそのまま 64 ビット汎用レジスタおよび `i64` スロットに格納する。

- **`ValType::Float64` の追加**：`ValType` へ `Float64`（ワイヤタグ `5`、`schema_version >= 2` で許可）を追加する。`may_be_heap_ptr()` および `trace_in_ptr_mask()` はともに `false` とし、浮動小数点ビット列が誤って `ptr_mask` でポインタ走査されたり Perceus 参照カウント操作を受けたりする可能性を完全に排除する。
- **`FloatLit` とフラグ拡張**：`FrontendExpr::FloatLit(f64)`（式タグ `26`、固定 8 バイトのリトルエンディアン IEEE-754 ビット列でエンコードし、`PartialEq` は `to_bits()` 一致で判定する）および `CoreExpr::FloatLit(u64)` を追加する。また `MCORE_BIN_FLAG_EXT_V2 = 0x0008` を `MCORE_BIN_KNOWN_FLAGS_V2` へ追加し、`Float64`、`FloatLit`、または拡張 `PrimOp`（タグ `>= 14`）を含むモジュールで自動的に `schema_version = 2` と同フラグを設定する。`v1` ストリームにこれらが現れた場合はデコードエラーとする。

### 2. 拡張 `PrimOp` 群の意味論と定数畳み込み（[src/mcore.rs](../../src/mcore.rs)、[src/mssa.rs](../../src/mssa.rs)）

| 分類 | 追加 `PrimOp`（ワイヤタグ） | 引数数と結果型 | 備考 |
| --- | --- | --- | --- |
| ビット・シフト | `BitAnd` (`14`), `BitOr` (`15`), `BitXor` (`16`), `BitNot` (`17`), `Shl` (`18`), `AShr` (`19`), `LShr` (`20`) | 2 引数（`BitNot` のみ 1 引数）、`Scalar` | シフト量は `rhs & 63` でマスクする |
| 符号なし整数 | `UDiv` (`21`), `UMod` (`22`), `ULt` (`23`), `ULe` (`24`), `UGt` (`25`), `UGe` (`26`) | 2 引数、`Scalar` | 零除算時は `Div`/`Mod` と同じく `0` を返す |
| 浮動小数点演算 | `FAdd` (`27`), `FSub` (`28`), `FMul` (`29`), `FDiv` (`30`), `FNeg` (`31`), `FSqrt` (`32`), `FAbs` (`33`) | `FNeg`/`FSqrt`/`FAbs` は 1 引数・他は 2 引数、`Float64` | IEEE-754 `f64` 演算のビット列を返す |
| 浮動小数点比較 | `FEq` (`34`), `FNe` (`35`), `FLt` (`36`), `FLe` (`37`), `FGt` (`38`), `FGe` (`39`) | 2 引数、`Scalar`（`0` または `1`） | IEEE-754 全順序でない `NaN` 比較規約に従う |
| 数値変換・丸め | `IntToFloat` (`40`), `FloatToInt` (`41`), `FRound32` (`42`) | 1 引数（`IntToFloat`・`FRound32` は `Float64`、`FloatToInt` は `Scalar`） | `FloatToInt` は `f64` 零方向切り捨て、`FRound32` は `f64 -> f32 -> f64` 丸め（Wasm `f64.promote_f32(f32.demote_f64(x))`）を行う |
| 文字列・文字 | `StrLen` (`43`), `StrByteAt` (`44`), `CharToStr` (`45`), `IntToStr` (`46`), `StrSlice` (`47`) | `StrLen`/`CharToStr`/`IntToStr` は 1 引数、`StrByteAt` は 2 引数、`StrSlice` は 3 引数 | `CharToStr`/`IntToStr`/`StrSlice` は `TAG_STRING`（`HeapPtr`）を返す |

- **`mCore` での純度と最適化**：新規 `PrimOp` はすべて `TotalPure` とする（`UDiv`/`UMod` を除き、`Div`/`Mod` 同様に非零仮定なしの零除算安全仕様に合わせる場合は `PartialPure` にしうるが、零入力時に安全値 `0` を返す純粋定義であれば既存の純粋最適化と整合する；ただし既存 `Div`/`Mod` に倣い `UDiv`/`UMod` のみ `PartialPure` とする）。整数定数・浮動小数点定数の定数畳み込みと `CSE` キー符号化へすべての新規 `PrimOp` を組み込む。
- **文字列プリミティブ境界**：`StrLen` は `TAG_STRING` のヘッダオフセット `8` にあるバイト長を返す（NULL または非文字列なら `0`）。`StrByteAt(s, idx)` は `0 <= idx < len` ならオフセット `16 + idx` の符号なしバイト値（`0..=255`）を返し、範囲外なら `-1` を返す。`CharToStr(cp)` は Unicode スカラ値（不正値は U+FFFD `0xFFFD` へ置換）を 1–4 バイトの UTF-8 へ符号化して `TAG_STRING` に格納する。`IntToStr(n)` は符号付き 64 ビット整数（`i64::MIN` を含む）を 10 進 ASCII 文字列の `TAG_STRING` へ変換する。`StrSlice(s, start, len)` は境界クランプ済み部分バイト列を新規 `TAG_STRING` へ複製する。

### 3. 全 3 バックエンドの命令生成（[src/wasm.rs](../../src/wasm.rs)、[src/native/aarch64.rs](../../crates/mimoid-native/src/aarch64.rs)、[src/native/x86_64.rs](../../crates/mimoid-native/src/x86_64.rs)）

- **Wasm32**：`Float64` 演算には `i64 -> f64.reinterpret_i64` と `f64.reinterpret_i64` を介して Wasm 標準 `f64.*` 命令、`i64.div_u`/`rem_u`/`lt_u`、および `i64.and`/`or`/`xor`/`shl`/`shr_s`/`shr_u` を直接出力する。`CharToStr`・`IntToStr`・`StrSlice`・`StrByteAt`・`StrLen` は `has_str_ext_prims` が真のときのみ補助関数を追加生成し、使わないモジュールのコードサイズを増やさない。
- **ネイティブ AArch64 / x86_64**：
  - AArch64 は `D0`/`D1` スカラー浮動小数点レジスタへ `fmov` で `x0..x28` から転送し、`fadd`/`fsub`/`fmul`/`fdiv`/`fneg`/`fsqrt`/`fabs`/`fcmp`/`scvtf`/`fcvtzs`/`fcvt` を生成し、ビット演算には `lslv`/`lsrv`/`asrv`/`udiv` を用いる。
  - x86_64 は `XMM0`/`XMM1` へ `movq`（`66 48 0F 6E` / `7E`）で転送し、SSE2 スカラー命令（`addsd`〜`divsd`、`sqrtsd`、`ucomisd`、`cvtsi2sd`、`cvttsd2si`、`cvtsd2ss`/`cvtss2sd`）および `CL` シフト、`xor rdx, rdx; div` を生成する。
  - `CharToStr`・`IntToStr`・`StrSlice` の各ランタイムヘルパは `has_str_ext_prims` が真のときのみ出力し、既存ワークロードの `mem_insns` 予算（`<= 1160`）へ一切影響を与えない。

## テスト設計

1. `MCOR` v2 ラウンドトリップとバリデーション（`tests/float_bitwise_and_string_prims_adr0020.rs`）：`ValType::Float64`、`FloatLit`（`0.0`、`-0.0`、通常値、`NaN` のビット保存）、全新規 `PrimOp`（タグ `14..=47`）のシリアライズと v1 拒否を検証する。
2. Wasm32、macOS AArch64 実行、および Linux x86_64 コード生成の横断実行検証：
   - IEEE-754 算術（四則・`FNeg`・`FSqrt`・`FAbs`）、比較（`NaN` に対する `FEq == 0` かつ `FNe == 1`）、`IntToFloat` / `FloatToInt` / `FRound32` の精度丸め。
   - ビット演算（`BitAnd`、`BitOr`、`BitXor`、`BitNot`、`Shl`、`AShr`、負値に対する `LShr`）および符号なし 64 ビット比較・除剰余（負の最高位ビット立つ `u64::MAX - 1` 等）。
   - `StrLen`、`StrByteAt`（範囲内・範囲外 `-1`）、`CharToStr`（ASCII・日本語 3 バイト・絵文字 4 バイト・不正サロゲート置換）、`IntToStr`（`0`、`42`、`-123456`、`i64::MIN`）、および `StrSlice`。
3. 既存テスト・`adr0015` AArch64 `mem_insns <= 1160` 予算・`--no-default-features`・`c-abi` の回帰がないことを検証する。

## 不変条件と境界

| ID | 不変条件 | 確認観点 |
| --- | --- | --- |
| I1 | `ValType::Float64` は非ポインタとして扱われ、`ptr_mask` と Perceus RC と衝突しない | `Float64` ビット列（`0.0`、`-1.0`、`NaN`、整数アライン互換ビット列）がコンストラクタ格納と `Force` を経由しても解放時クラッシュしないこと |
| I2 | `MCOR` v1 および新機能未使用の v2 バイナリとの完全な後方互換を保つ | 新機能未使用時は既存ヘッダと一致し、v1 ヘッダへの `Float64`/`FloatLit`/拡張 `PrimOp` 混入は拒否されること |
| I3 | IEEE-754 演算・丸め・`NaN` 比較と符号なし・ビット演算が Wasm32 とネイティブで一致する | Wasm と ARM64 の全算術・比較・丸め出力がビット単位・数値単位で完全一致すること |
| I4 | `StrLen`、`StrByteAt`、`CharToStr`、`IntToStr`、`StrSlice` が UTF-8 と `i64::MIN` 境界を安全に処理する | 空文字列・範囲外添字・4 バイト UTF-8 文字・`i64::MIN` が Wasm と ARM64 双方で正しく動作すること |
| I5 | 拡張文字列ヘルパ未使用プログラムのコードサイズと `mem_insns` 予算を増やさない | [ADR 0015](0015-known-closure-and-constructor-unboxing.md) の `mem_insns <= 1160` および既存全テストが回帰なく通過すること |

### 境界と既知条件の整理

| 境界条件 | 期待される振る舞い | 対応不変条件 |
| --- | --- | --- |
| `NaN` に対する `FEq` と `FNe` | IEEE-754 に従い `FEq` は `0`、`FNe` は `1` を返す | I3 |
| `UDiv` / `UMod` の除数 `0` | 既存の `Div`/`Mod` と同じくトラップせず `0` を返す | I3 |
| `LShr` と `AShr` の負値および `>= 64` シフト量 | シフト量は `& 63` でマスクし、`LShr` は `0` 埋め、`AShr` は符号拡張する | I3 |
| `IntToStr(i64::MIN)` | `-9223372036854775808` をオーバーフローなく生成する | I4 |
| `StrByteAt(s, idx)` の負または `>= len` 添字、`CharToStr` の範囲外コードポイント | 前者は `-1` を返し、後者は U+FFFD UTF-8（`\xEF\xBF\xBD`）を返す | I4 |

## 受け入れ基準

- A1：`docs/adr/0020-float64-bitwise-and-string-primops.md` の不変条件 `I1`–`I5` を検証するテスト（Wasm32 実行・ARM64 実行・x86_64 コード生成）がすべて成功する。
- A2：既存全テストと `--no-default-features` / `--features c-abi` ビルドが成功し、`Cargo.toml` の `[dependencies]` が空のまま保たれる。
