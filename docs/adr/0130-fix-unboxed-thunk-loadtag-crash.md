# ADR 0130: 非ボックス化直積と非ボックス化直和の未強制サンクおよび既定値なし Case による LoadTag クラッシュの修正

Status: proposed

## 文脈

[ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) の導入後、`mimoid`（`9eecb7d`）でコンパイルした `peg-hs` の `Recover` および `Emet` パーサーを実行すると、最適化の有無にかかわらず `SIGSEGV`（終了コード `139`、`EXC_BAD_ACCESS (code=1, address=0x5)`）で異常終了する。
調査の結果、非ボックス化直積（`_UTuple{n}`）と非ボックス化直和（`_USum{k}_{i}`）の構築側と分解側の不変条件の破綻、および `default: None` を持つ `CoreExpr::Case` のフォールスルー処理が組み合わさって、タグ付き即値 `0x1` に対する `LoadTag` 命令が生成されていることが判明した。
本 ADR は、このクラッシュの根本原因を除去し、再発を構造的に防ぐ修正方針を定める。

## 調査した事項

`/tmp/mimoid-rebench-0129/recover/entry` および `entry_noopt` を空入力で実行したところ、いずれも `exit=139` で終了し、`lldb` 上で `Peg__Runtime__Internal__lam5446 + 1532` の `ldrsw x13, [x24, #0x4]` において `EXC_BAD_ACCESS (code=1, address=0x5)` で停止した。
直後の比較即値は `0x49c77a3`（10 進数 `77363107`）であり、これは `languages/common/src/ir.rs:12-19` の `ctor_hash("_USum3_0")` の値と一致する。
`Peg.Runtime.Internal`（`peg-hs` `Peg/Runtime/Internal.hs:423,428`）は `type Res# a = (# (# Int#, a #) | (# #) | (# Int#, Text, Maybe Text #) #)` を返し、`77363107`（`_USum3_0`）、`5705270`（`_USum3_1`）、`43807869`（`_USum3_2`）が `Res# a` の 3 つの選択肢に対応する。
また、`/tmp/mimoid-rebench-0129/emet/entry` も空入力で同様に `exit=139` で終了することを確認した。

`/tmp/mimoid-rebench-0129/recover/mssa.txt` の `Peg__Runtime__Internal__lam5446`（30295 行目以降）と `Peg__Runtime__Internal__lam3968`（17483 行目以降）を調べた結果、クラッシュ箇所は `bb16` の `LoadTag { dst: 47, src: 26 }`（`lam5446:30376`）および `bb46` の `LoadTag { dst: 154, src: 78 }`（`lam3968:17768`）に一致する。
いずれの箇所でも直前の `Force` と `ExcCheck` を通過した戻り値が `0x1`（`BoxInt(0)`）になっており、[`SsaInst::LoadTag`](../../crates/mimoid-native/src/aarch64.rs#L5497-L5503) が `ldrsw x13, [x24, #0x4]` として `0x1 + 0x4 = 0x5` を参照している。

戻り値 `0x1` が生成された直接の原因は、次の 3 点の連鎖にある。

1. **構築側でのサンク化**: `languages/haskell/src/lower.rs:1536-1551` の `build_unboxed_con` が、`_UTuple{n}` と `_USum{k}_{i}` のフィールド式に対しても `self.delay(f, &mut binds)` を呼び出している。`delay`（`lower.rs:1320-1342`）は `is_strict_scalar_or_unlifted`（`lower.rs:1308-1317`）が `App`、`Prim`、`Force` 以外を偽と判定するため、`_USum3_0` の内側にある `(# Int#, a #)`（`_UTuple2`、タグ `50305942`）のような複合式を遅延サンク（`AllocThunk`）で包む。実際に `mssa.txt:14117-14118` 等で `AllocThunk` が `AllocCon { tag: 77363107, fields: [thunk] }` へ渡されていることを確認した。
2. **分解側での `force` 省略**: `languages/haskell/src/lower.rs:2887-2892` の `Pat::Con` ローワリングが、`name.starts_with("_UTuple") || name.starts_with("_USum")` の場合に `force(var(v))` を省略して `var(v)` をそのまま `case_expr` の被検査値にしている。そのため、`lam5446` の `bb24`（`mssa.txt:30417-30423`）のように `_USum3_0` から取り出したフィールド `v50`（実体は未強制の `THUNK`、タグ `0x54484e4b`）に対して `force` なしで `LoadTag` が実行され、`_UTuple2`（`50305942`）との比較が偽になる。
3. **既定値なし `Case` のサイレント `0` 返却**: `Pat::Con` は `Ctor::Data { many: false, .. }` である `_UTuple2` に対して `default = None` の `case_expr` を生成する（`lower.rs:2885-2886`）。`crates/mimoid-ir/src/mssa.rs:1198-1202` および `2848-2852` は `default: None` の分岐に対して `ConstInt { val: 0 }` を生成し、`box_unbox` パスが戻り値型 `Unknown` に合わせて `BoxInt(0)`（タグ付き即値 `0x1`）へ変換する。結果として、失敗したタグ比較が例外やトラップにならず `0x1` を返し、呼び出し元の `LoadTag` で `SIGSEGV` を引き起こす。

## 実装すること

1. **構築側でのアンリフテッド値の非サンク化**:
   - `languages/haskell/src/lower.rs` の `build_unboxed_con` および `is_strict_scalar_or_unlifted` を修正し、`_UTuple*` と `_USum*` のようなアンリフテッド型式（`MakeCon` やそれを返す `Let` / `Case` / `If`）を `AllocThunk` で包まないようにする。
   - あわせて、`local_group`（`lower.rs:3084-3118`）等でアンリフテッド型の変数を束縛する場合も `LetRec` によるサンク化を避け、正格に評価する。
2. **分解側での `force` 省略の撤回**:
   - `languages/haskell/src/lower.rs:2887-2891` の `name.starts_with("_UTuple") || name.starts_with("_USum")` による `force` 省略を削除し、すべての `Pat::Con` で `force(var(v))` を生成する。
   - 既知コンストラクタに対する余分な `Force` は、`crates/mimoid-ir/src/mcore.rs` の `simplify_core`（9675-9700 行）および MSSA の型とエイリアス情報によりコンパイル時に消去されるため、正しさと性能を両立できる。
3. **`default: None` の `CoreExpr::Case` における防御的トラップ**:
   - `crates/mimoid-ir/src/mssa.rs:1198-1202` および `2848-2852` において、`default: None` の `Case` でどの分岐にも一致しなかった場合のフォールバックを `ConstInt(0)` のサイレント返却から、実行時エラー送出（`ExcThrow`）または到達不能トラップへ改める。これにより、万一タグ不整合が起きても下流での `0x1` 参照による遅延 `SIGSEGV` にならず、不整合の発生箇所で直ちに検出できる。

## 実装しないこと

- [ADR 0125](0125-unboxed-tuples-sums-and-state-token-elimination.md) が定めた `State# s` 幽霊トークン消去および `_UTuple` / `_USum` の呼び出し規約自体の廃止や巻き戻し。
- 任意のボックス化データ型に対する正格化（レイジーなフィールドの正格評価への変更）。

## 不変条件

- I1: `_UTuple{n}` または `_USum{k}_{i}` を内包するアンリフテッドコンストラクタ（例: `(# (# Int#, a #) | (# #) | (# Int#, Text, Maybe Text #) #)`）をローワリングしたとき、そのフィールドに別のアンリフテッドコンストラクタ式を渡しても `AllocThunk`（`LetRec` / 非正格 `Let`）で包まれない。
- I2: `_UTuple{n}` および `_USum{k}_{i}` のパターンマッチ（`Pat::Con`）は、被検査値が実行時にサンクであった場合でも、`LoadTag` の前に強制評価されるか、構築時点でサンク化されていないため、正しいコンストラクタタグが読み取られる。
- I3: `default: None` を持つ `CoreExpr::Case` が実行時にいずれの `alts` のタグにも一致しない場合、タグ付き即値 `0x1`（`BoxInt(0)`）をサイレントに返さず、例外またはトラップで停止する。
- I4: `peg-hs` の `Recover` および `Emet` パーサーを `mimoid` でコンパイルし、空入力およびフィクスチャ入力で実行したとき、`SIGSEGV`（`EXC_BAD_ACCESS`）を発生させずに正しいパース結果と終了コードを返す。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| `case (# (# 1#, 2# #) \| \| #) of (# (# a, b #) \| \| #) -> a +# b` | サンク由来のタグ不一致を起こさず `3#` を返す | I1, I2 |
| 遅延束縛された `_UTuple2` に対するパターンマッチ `let t = (# 1#, 2# #) in case t of (# a, b #) -> a +# b` | `LoadTag` 前に強制評価され `3#` を返す | I2 |
| `default: None` の `CoreExpr::Case` に一致しないタグ値を渡す | `0x1` を返さず例外またはトラップで失敗する | I3 |
| `peg-hs` `Recover` / `Emet` パーサーを空入力およびテストフィクスチャで実行 | `SIGSEGV`（exit 139）せず正常終了する | I4 |

## 受けいれ条件

- A1: `mimoid` の既存テストスイート（`cargo test`）がすべてパスする。
- A2: 不変条件 `I1` から `I3` を検証する単体テストが `languages/haskell/tests/` および `crates/mimoid-ir/tests/` に追加され、すべてパスする。
- A3: `peg-hs` の `Recover` および `Emet` パーサーを `--no-opt` および通常最適化の両方でコンパイル・実行し、`SIGSEGV` なく全テストおよびベンチマーク入力を通過する。

## テスト設計

`languages/haskell/tests/` および `crates/mimoid-ir/tests/` に以下のテストを追加し、先行して失敗を確認したうえで実装を行う。

- `adr0130_i1_nested_unboxed_sum_tuple_not_thunked`: `(# (# Int#, a #) | (# #) | (# Int#, Text, Maybe Text #) #)` を構築および分解する関数をローワリングし、`_USum3_0` のフィールドが `AllocThunk` で包まれないことと実行結果が正しいことを検証する。
- `adr0130_i2_lazy_unboxed_scrutinee_forced_before_loadtag`: 遅延束縛（`let` 等）経由でサンクになりうる `_UTuple2` / `_USum` をパターンマッチしたとき、`LoadTag` 前に強制評価されて正しい分岐へ進むことを実行結果で検証する。
- `adr0130_i3_case_without_default_traps_on_mismatch`: `default: None` の `CoreExpr::Case` に対して不一致タグを入力したとき、即値 `0`（`0x1`）を返さずに例外またはトラップとなることを検証する。
- `adr0130_a3_peghs_recover_emet_no_sigsegv`: `peg-hs` の `Recover` と `Emet` パーサーを空入力および既存フィクスチャで実行し、`exit 139` が発生せず期待出力と一致することを検証する。

## トレードオフ

`Pat::Con` で `_UTuple*` と `_USum*` に対しても `force(var(v))` を生成すると、構築側が非サンクであっても静的解析で `Force` を消去できない経路（未知関数からの戻り値など）では実行時に 1 回のタグ検査（`TAG_THUNK` 判定）が残る。
しかし、`build_unboxed_con` での非サンク化と `mcore.rs` の `simplify_core` による既知コンストラクタ上の `Force` 消去を組み合わせることで、ホットパスの大部分では `Force` が残りにくいうえ、残った箇所でも `SIGSEGV` より安全性を優先できる。
また、`default: None` の `Case` で `ConstInt(0)` の代わりに例外またはトラップを emit するとコードサイズがわずかに増えるが、到達不能パスであるため実行時の分岐予測とホットパス性能への影響は無視できる。

## 参考文献

- [ADR 0125: State# 幽霊トークン消去と UnboxedTuples / UnboxedSums の非ボックス化](0125-unboxed-tuples-sums-and-state-token-elimination.md)
- `languages/haskell/src/lower.rs`（1308-1342 行、1536-1551 行、2881-2893 行）
- `languages/common/src/ir.rs`（12-19 行）
- `crates/mimoid-ir/src/mcore.rs`（9675-9700 行）
- `crates/mimoid-ir/src/mssa.rs`（1198-1202 行、2848-2852 行）
- `crates/mimoid-native/src/aarch64.rs`（5497-5503 行）
