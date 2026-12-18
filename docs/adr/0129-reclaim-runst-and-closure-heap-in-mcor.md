# ADR 0129: MCOR の Perceus RC 漏れ、循環 MakeImmortal、および大アリティマスクによるヒープ残留の解消

Status: accepted-pending

## 文脈

`tett23/emet` の [ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)（`Emet.mcor` 組み込みパーサ）の再検証では、[ADR 0120](0120-peghs-0136-parser-compilation.md) と [ADR 0121](0121-unicode-decimal-escapes-and-builder-tail-recursion.md) によって文字欠落と 64 MiB スタックオーバーフローが解消され、フィクスチャ 38 件および `stdlib` 全件で `libpeghs` と一致する CST と診断が得られた。
しかし、1,342 件の連続パースを実行すると、`__mimoid_drop` 呼び出し後も `__mimoid_heap_in_use()` が単発で最大 `+1.20 GB`（`stdlib/List.emet` 6,607 B、所要 14.73 秒）残留し、プロセス全体で `36.2 GB`（`vmmap`）に達して完了できない問題が顕在化した。

後続の [ADR 0127](https://github.com/tett23/mimoid/blob/main/docs/adr/0127-perceus-rc-borrowing-and-freelist-optimization.md)（`13824bf`）により `RefNew`、`RefSet`、および `ArraySet` の二重 `Dup` は修正されたものの、`mimoid` ローカル `HEAD`（`a720436`）においても実行終了後のヒープ残留は解消されていない。
本 ADR は、MCOR（Mimoid Core IR）の Perceus RC（参照カウント）推論、循環クロージャの非循環化、サンク強制適用、公開 FFI 境界、および大アリティコンストラクタ解放の 6 つの未修正欠陥を解消し、処理完了後のヒープ残留をゼロにすることを定める。

## 調査した事項

`emet` `.worktrees/impl-adr-0071-v2` および `mimoid` 固定コミット `9e83e775edc8b42ed98643398831abf85bbd13b5`（`9e83e77`）とローカル `HEAD` `a720436ef13787fef3dd722f2727c1bedb6affe9`（`a720436`）を対象に、静的コード読解と実行時全ヒープ走査を実施した。
調査の詳細は `tett23/emet` の調査報告書 `docs/research/2026-12-18-mimoid-mcor-heap-retention.md` に記録した。

ランタイムのフリーリスト機構とヒープ使用量計測は正常に動作していた。
`__mimoid_alloc` と `__mimoid_free_cell`（`aarch64.rs:940-1070, 1625-1694` および `x86_64.rs:985-1065, 1695-1775`）は `<= 256 B` ブロック回収時と `> 256 B` の専用 `mmap` 返却時の双方で `DATA_OFF_HEAP_USED` を減算し、`__mimoid_force`（`aarch64.rs:2150-2151, 2278-2279`）もキャッシュ置換時に旧クロージャを `__mimoid_drop` している。

ヒープ残留の直接原因は、以下の 7 つの欠陥の複合であることが判明した。
このうち #3 は [ADR 0127](https://github.com/tett23/mimoid/blob/main/docs/adr/0127-perceus-rc-borrowing-and-freelist-optimization.md) で修正済みであり、残る #1、#2、#4、#5、#6、#7 の 6 件が `mimoid` `HEAD`（`a720436`）でも未修正であることを実コードで確認した。

| ID | 欠陥 | 確認した事実とメカニズム | 主な該当箇所（`9e83e77` / `HEAD` `a720436`） | `HEAD` 状況 |
| --- | --- | --- | --- | --- |
| #1 | `TailApplyClosure` の RC 欠落と中間 PAP 漏れ | `is_trampoline_candidate_func` が全 `TailApplyClosure` 保持関数を登録して展開をスキップし、`insert_perceus_rc_in_func` も `_ => {}` に落ちるため `Dup` と `Drop` が入らない。また `args.len() >= 2` の部分適用ループで中間 PAP（部分適用クロージャ）を `__mimoid_drop` せず上書きする。`<empty>` 残留 `1,643,720 B` の 64.3% を占める。 | `mssa.rs:7673-7680, 7690, 7718-7742, 7996-8162`（`HEAD`: `7764-7771, 7781-7833, 8253`）、`aarch64.rs:6188-6194`、`x86_64.rs:6369-6376` | 未修正 |
| #2 | 循環 `LetRec` と `newtype P` ラップ相互再帰への `MakeImmortal` | `lower_bind_group` がローカル再帰関数を `CycleMode::Blackhole` 付き `let_rec` と自己捕捉 `Closure`（または `Peg__Runtime__Internal__suffixes` や `manyMemoS` のような `newtype P` ラップ相互再帰サンク）に変換し、`mssa` が毎回 `MakeImmortal`（`rc = i32::MAX`）を発行する（468 個の強連結成分、以下 SCC）。 | `lower.rs:2559-2574`、`mssa.rs:1366, 1564, 1737, 1749, 1767`（`HEAD`: `1374, 1542, 1573, 1746, 1758, 1776`）、`aarch64.rs:5191-5199` | 未修正 |
| #3 | `RefNew`、`RefSet`、および `ArraySet` の二重 `Dup` | MSSA の `Dup` に加えてネイティブ側でも `__mimoid_dup` を呼んでいた。 | `mssa.rs:7781-7795`、`aarch64.rs:2756, 2815, 2933`、`x86_64.rs:2845, 2907, 3030` | 修正済み（`13824bf`） |
| #4 | `__mimoid_apply1` の `TAG_THUNK` 強制後 `Drop` 漏れ | `clo` が `TAG_THUNK` のとき `__mimoid_force` は所有権付きの `real_clo` を返すが、飽和ディスパッチおよび部分適用リターンのいずれでも `real_clo` を `__mimoid_drop` しない。 | `aarch64.rs:1887-1972`（`HEAD`: `1920-2005`）、`x86_64.rs:1970-2063`（`HEAD`: `2004-2097`） | 未修正 |
| #5 | 公開 FFI 引数 `peghs_parse_cbor_cst` の所有権不一致 | `lower.rs` が引数を `FrontendValType::Unknown` として生成し、`insert_perceus_rc` が `ValType::Bytes` 以外を `borrowed` と扱うため、Rust 側が `rc = 1` で渡した入力 `TAG_BYTEARRAY` が常に +1 RC 残留する。 | `lower.rs:980-982`、`mssa.rs:8309-8326`（`HEAD`: `8442-8474`）、`emet/src/parser_backend.rs:182, 193-202, 243` | 未修正 |
| #6 | 大アリティコンストラクタ（`arity > 32`）の 32-bit `ptr_mask` 打ち切り | `emit_init_con_fields` が `ptr_mask` を `u32`（`idx < 32`）で生成し、`__mimoid_drop` の `mask_loop` も下位 32 ビットのみ走査するため、407 フィールドの `Peg'Store` 解放時にフィールド `32..406`（375 子要素）がリークする。 | `aarch64.rs:1561-1602, 6024-6038`（`HEAD`: `1582-1615, 6207-6221`）、`x86_64.rs:6270-6283`（`HEAD`: `1640-1680, 6459-6473`）、`wasm.rs`（`HEAD`: `2135-2175, 7725-7745`） | 未修正 |
| #7 | `SsaTerm::TailCall` の `borrowed` 引数 `Drop` 漏れ | `callee_borrowed` に含まれる引数でも `!borrowed_vregs.contains(&a)` なら `moved` に入る一方 `Dup` は出されないため `Drop` が抑止される。また `is_pub` 関数（Haskell トップレベル関数すべて）が展開対象外となっている。 | `mssa.rs:7720-7726, 8002-8034`（`HEAD`: `7811-7817, 8102-8107`）、`lower.rs:980-982` | 未修正 |

第 8 のリーク要因が存在しないことと、6 つの未修正欠陥の解消で残留が完全に消えることも実測で確定した。
中間パッチ適用後の全ヒープ走査（`mmap_hook2.c` 131,072 スロット、`overflow=0`、`unreached=0 B`）により、未到達リークが存在しないことを証明した。
さらに、#1 から #7 と `newtype P` ラップ相互再帰をすべて解消する実験パッチを適用し、`<empty>`（0 B）、`Map.emet`（1,515 B）、`ByteString.emet`（2,269 B）、`Text.emet`（2,403 B）、および `List.emet`（6,607 B）の全ケースで `__mimoid_drop(tup)` 後の残留が `0 B`（`leaked = 0 B`）になることを確認した。

## 実装すること

未修正の 6 つの欠陥に対し、以下の 6 項目を実装する。

1. **`SsaTerm::TailApplyClosure` の選択的展開または所有権規約と中間 PAP 解放（#1）**:
   - `crates/mimoid-ir/src/mssa.rs` の `expand_non_transferring_tail_calls`（および `is_trampoline_candidate_func`）において、`args.len() >= 2` または owned 値を含む `TailApplyClosure` を選択的に展開（非末尾化）し、Perceus RC の `Dup` と `Drop` を適用する。
   - 多引数適用を伴うネイティブヘルパまたは展開経路では、中間 PAP を上書きする前に必ず `__mimoid_drop` で解放する。
2. **`SsaTerm::TailCall` の `callee_borrowed` 引数漏れ修正（#7）**:
   - `crates/mimoid-ir/src/mssa.rs` において、非展開の `TailCall` 先（`is_pub` 関数や自己再帰を含む）へ owned 引数（`!borrowed_vregs.contains(&a)`）を渡す場合、`callee.borrowed_params` から当該引数位置を除外し（または `callee_borrowed` 扱いを外して呼び出し先で owned として消費または `Drop` させ）、所有引数の `Drop` 抑止を防ぐ。
3. **循環クロージャおよび `newtype P` ラップ相互再帰の非循環化と `MakeImmortal` 排除（#2）**:
   - `languages/haskell/src/lower.rs` および `crates/mimoid-ir/src/mssa.rs` に `break_cyclic_closure_letrecs`（相当の非循環化パス）を導入し、素の `Closure` SCC および `newtype P` ラップ相互再帰 SCC（`suffixes`、`manyMemoS` 等）を非循環化して、クロージャおよび相互再帰パーササンクに対する `SsaInst::MakeImmortal` の発行を排除する。
4. **`__mimoid_apply1` の `TAG_THUNK` 強制後 `real_clo` 解放（#4）**:
   - `crates/mimoid-native/src/aarch64.rs` および `crates/mimoid-native/src/x86_64.rs` の `__mimoid_apply1` において、`TAG_THUNK` を `__mimoid_force` して得た所有クロージャ `real_clo` を、飽和ディスパッチ後（末尾分岐を `bl` と `__mimoid_drop` に変更）および部分適用リターン後の双方で必ず `__mimoid_drop` する。
5. **公開 FFI エントリ引数の owned 化（#5）**:
   - `languages/haskell/src/lower.rs` または `crates/mimoid-ir/src/mssa.rs` において、内部から参照されない公開 FFI エントリ関数（`peghs_parse_cbor_cst` 等）の引数を owned 化する（または適切な `FrontendValType::Bytes` を付与し、呼び出し元が `rc = 1` で所有権を移譲する規約と整合させる）。
6. **`arity > 32` コンストラクタの全フィールド解放（#6）**:
   - `crates/mimoid-native/src/aarch64.rs`、`crates/mimoid-native/src/x86_64.rs`、および `crates/mimoid-wasm/src/wasm.rs` の `emit_init_con_fields` と `__mimoid_drop` において、32-bit `ptr_mask` による打ち切りを廃止し、拡張ビットマップ（または uniform boxing 前提の `tag != TAG_THUNK && arity > 32` における全フィールド走査）でフィールド `32..` を漏れなく解放する。

## 実装しないこと

- 参照カウント方式から外部 GC（Boehm GC 等）への移行。
- `peg-hs` 上流のパーサ生成アルゴリズムや文法の変更。
- 関数やクロージャを含まない純粋な循環データ構造（無限リスト等）に対する `MakeImmortal` の撤廃。

## 型とデータ構造

大アリティコンストラクタ（#6）および非循環化対象 SCC（#2）について、IR とオブジェクトレイアウトの扱いを以下のとおり定める。

1. **`arity > 32` コンストラクタのポインタ情報**:
   - コンストラクタ生成時（`emit_init_con_fields`）は `arity <= 32` の既存パスでは 32-bit `ptr_mask` を維持する。
   - `arity > 32` のコンストラクタでは、全フィールド分のポインタビットを保持する拡張ビットマップ領域を末尾またはヘッダ拡張として配置するか、あるいは全フィールドが統一ボックス表現（ヒープポインタまたはタグ付きスカラー即値）である前提のもと `tag != TAG_THUNK && arity > 32` の場合に全 `arity` 個のスロットをポインタ判定して `__mimoid_drop` する。
2. **非循環化対象 SCC（`break_cyclic_closure_letrecs`）**:
   - `lower_bind_group` が生成する `CycleMode::Blackhole` 付き `let_rec` のうち、束縛先が `Closure` である SCC、および `newtype` 単一コンストラクタ（`P(...)` 等）でラップされた関数サンクの相互再帰 SCC を変換対象とし、自己参照と相互参照を引数渡しまたは明示的束縛へ書き換えることで `MakeImmortal` の対象外とする。

## 不変条件

- I1: `TailApplyClosure`（2 引数以上の部分適用または owned 引数を含む末尾クロージャ適用）および非展開 `TailCall`（`is_pub` 関数や自己再帰への owned 引数渡し）を含む関数を実行して戻り値を `__mimoid_drop` した後、`__mimoid_heap_in_use()` が実行前と一致する。
- I2: 素の `Closure` SCC または `newtype` ラップ相互再帰 SCC を含むローカル再帰束縛をコンパイルした MCOR は、当該 SCC に対して `SsaInst::MakeImmortal` を発行せず、評価と戻り値の `__mimoid_drop` 後に `__mimoid_heap_in_use()` が実行前と一致する。
- I3: `TAG_THUNK` に包まれたクロージャを `__mimoid_apply1` で飽和適用または部分適用して戻り値を `__mimoid_drop` した後、`__mimoid_force` が返した実体クロージャを含め `__mimoid_heap_in_use()` が実行前と一致する。
- I4: 内部参照されない公開 FFI エントリ関数へ `rc = 1` で所有権移譲された `TAG_BYTEARRAY` 引数を渡して実行し戻り値を `__mimoid_drop` した後、入力バイト列が解放されて `__mimoid_heap_in_use()` が実行前と一致する。
- I5: 33 個以上のポインタフィールドを持つコンストラクタを生成して `__mimoid_drop` したとき、インデックス 32 以降を含む全ポインタフィールドが解放されて `__mimoid_heap_in_use()` が実行前と一致する。
- I6: `peghs_parse_cbor_cst` に `stdlib/List.emet` 相当の入力を 100 回連続で与えて毎回戻り値を `__mimoid_drop` したとき、各回終了後の `__mimoid_heap_in_use()` が定数上限内に収まり単調増加しない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 2 引数以上の `TailApplyClosure` および `is_pub` への owned `TailCall` 後に `__mimoid_drop` | `__mimoid_heap_in_use()` が実行前と一致する | I1 |
| 素の `Closure` SCC と `newtype P` ラップ相互再帰 SCC の評価後に `__mimoid_drop` | `MakeImmortal` が発行されず `__mimoid_heap_in_use()` が実行前と一致する | I2 |
| `TAG_THUNK` 包みクロージャを `__mimoid_apply1` で飽和適用および部分適用後に `__mimoid_drop` | `real_clo` が解放され `__mimoid_heap_in_use()` が実行前と一致する | I3 |
| 公開 FFI エントリへ `rc = 1` の `TAG_BYTEARRAY`（0 B および非空）を渡し戻り値を `__mimoid_drop` | 入力バイト列を含め `__mimoid_heap_in_use()` が実行前と一致する | I4 |
| 32 フィールド、33 フィールド（境界 +1）、および 407 フィールドのコンストラクタを `__mimoid_drop` | 全フィールドが解放され `__mimoid_heap_in_use()` が実行前と一致する | I5 |
| `Emet.mcor` で `stdlib/List.emet` 相当を 100 回連続パースし毎回 `__mimoid_drop` | 各回の解放後 `__mimoid_heap_in_use()` が実行前と一致し単調増加しない | I6 |

## 受けいれ条件

- A1: `mimoid` 側の `adr0129` テスト群が `I1` から `I6` をすべて満たし、既存テストスイートに退行がない。
- A2: `Emet.mcor` に対して `<empty>`、`Map.emet`、`ByteString.emet`、`Text.emet`、および `List.emet` を実行し、`__mimoid_drop` 後の残留が全件 `0 B`（`leaked = 0 B`）である。
- A3: `emet` 側の `adr0071_i1_i2_builtin_parser_matches_libpeghs_on_fixtures_and_stdlib`（1,342 件および固定 5 件）がメモリ枯渇やタイムアウトなしで全件通過する。

## テスト設計

`crates/mimoid-native` および `languages/haskell` のテストスイートに以下の識別子名でテストを追加する。

- `adr0129_i1_tail_apply_closure_and_tail_call_reclaim_heap`: 2 引数以上の `TailApplyClosure`、owned 引数を伴う `TailApplyClosure`、および `is_pub` 関数への owned `TailCall` を実行し、`__mimoid_drop` 後に `__mimoid_heap_in_use()` が基準値に戻ることを検証する。
- `adr0129_i2_cyclic_closure_and_newtype_scc_emit_no_immortal`: 素の相互再帰クロージャと `newtype P` ラップ相互再帰サンクを含む Haskell コードをコンパイルし、MSSA IR に `MakeImmortal` が含まれないことと実行後のヒープ残留が `0 B` であることを検証する。
- `adr0129_i3_apply1_drops_forced_thunk_closure`: `TAG_THUNK` に包まれた多引数クロージャを部分適用および飽和適用し、`__mimoid_drop` 後に `__mimoid_heap_in_use()` が基準値に戻ることを検証する。
- `adr0129_i4_public_ffi_entry_consumes_owned_bytes_arg`: `rc = 1` の `TAG_BYTEARRAY` を公開 FFI 関数へ渡して実行し、戻り値の `__mimoid_drop` 後に入力バイト列が残留しないことを検証する。
- `adr0129_i5_large_arity_constructor_drops_fields_above_32`: 32、33、および 407 フィールドを持つコンストラクタ（各フィールドにヒープ割り当てオブジェクトを格納）を構築し、`__mimoid_drop` 後に全子要素が解放されて残留 `0 B` になることを検証する。
- `adr0129_i6_a1_a2_repeated_e2e_parse_does_not_leak`: `List.emet` 相当または同等の高負荷 MCOR を 100 回連続実行し、各回の解放後ヒープ使用量が定数上限内に収まることを検証する。
- `adr0129_a3_emet_1342_continuous_parse_completes`: `emet` 側ワークツリーで `cargo test adr0071_i1_i2_builtin_parser_matches_libpeghs_on_fixtures_and_stdlib` を実行し、全件通過とプロセス完了を確認する（手動結合検証）。

## トレードオフ

#1 の `TailApplyClosure` 対策について、トランポリン変換（B2）ではなく選択的展開（B1、実効上は全展開 A と同等）を採用する。
`probe_stack.c` による `List.emet` の実測比較では、トランポリン変換（B2、`trampolines_lowered = 2,758`）は `TAG_TRAMP_MORE` の確保解放によって実行時間が `26.0516 s`（B1 の `10.4272 s` に対し約 2.5 倍）へ悪化し、成果物サイズも `27,310,376 B` から `29,335,752 B`（約 +2.0 MB）へ増大した。
また、`List.emet` で `peak_stack` が約 `5.0 MiB` から `5.4 MiB` に達する主因は PEG パーサの非末尾再帰下降であり、展開によるスタック増加は `4,834.7 KiB` から `5,216.5 KiB`（`+381.8 KiB`）に留まるため、実行時間とコードサイズの均衡に優れる選択的展開を採る。

#2 の `MakeImmortal` 排除では、クロージャおよび `newtype` ラップ相互再帰サンクのみを非循環化の対象とし、純粋な循環データ構造への適用は残す。
これにより、無限リスト等の遅延データ構造の表現力を損なわずに、パーサコンビネータ等で毎回生成されるクロージャ群の永久固定を防げる。

#6 の `arity > 32` 解放では、全フィールド走査と拡張ビットマップの選択肢がある。
全フィールド走査は全フィールドが uniform boxing（ポインタまたはタグ付き即値）であることを前提とするため、将来的な unboxed スカラー混在に対する安全性を重視する場合は拡張ビットマップ方式を優先する。

## 参考文献

- `tett23/emet` 調査報告書: `docs/research/2026-12-18-mimoid-mcor-heap-retention.md`
- `tett23/emet` [ADR 0071: mimoid でコンパイルした peg-hs のパーサーを組み込む](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- [ADR 0120: 生成パーサーと peg-runtime の MCOR コンパイル](0120-peghs-0136-parser-compilation.md)
- [ADR 0121: unescape_string の Unicode 10 進数エスケープ対応と Builder / IO 末尾再帰によるスタック消費削減](0121-unicode-decimal-escapes-and-builder-tail-recursion.md)
- [ADR 0127: Perceus RC 借用推論の拡張とフリーリスト初期化の最小化](https://github.com/tett23/mimoid/blob/main/docs/adr/0127-perceus-rc-borrowing-and-freelist-optimization.md)
- `tett23/mimoid` `9e83e775edc8b42ed98643398831abf85bbd13b5` および `a720436ef13787fef3dd722f2727c1bedb6affe9`: `crates/mimoid-ir/src/mssa.rs`、`crates/mimoid-native/src/aarch64.rs`、`crates/mimoid-native/src/x86_64.rs`、`crates/mimoid-wasm/src/wasm.rs`、`languages/haskell/src/lower.rs`
