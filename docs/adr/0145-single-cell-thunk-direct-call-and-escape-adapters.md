# ADR 0145: 単一セルサンク、直接関数呼び出し、エスケープ限定アダプタ、およびプロファイラ帰属修正

Status: accepted-pending

## 文脈

現在の `mimoid` は、遅延サンクを 1 個作るたびにクロージャ用セル（`MakeClosure`）とサンク用セル（`AllocThunk`）の 2 個をヒープに確保し、ダミー引数 `__thunk_unit` を渡して `__mimoid_apply1` と `__mimoid_dispatch` を経由して評価している。
さらに、スカラー値を返すサンクであってもバックエンドが `result_traced` 情報を捨てて `eval_mask = 2` をハードコードしているため、評価済みサンクの強制ごとに不要な `__mimoid_dup` が発行されている。

加えて、ネイティブと Wasm の双方のバックエンドが引数を持つ全関数に対してクロージャアダプタ `__mimoid_adapter_N` を無条件に生成し、巨大な分岐表 `_mimoid_dispatch` や Wasm `funcref` テーブルの肥大化を招いている。
本 ADR は、`result_traced` の反映、単一セルサンクへの統合、直接関数ポインタ呼び出しとエスケープ関数限定アダプタ生成への移行、および `__mimoid_thunk_*` を誤計上する `profile_native_object` の修正を定める。

## 調査した事項

`tett23/mimoid`（`1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）のソースコードおよび計測ログ（`/tmp/mimoid-audit-2026-12-19/`）を確認した結果は次のとおりである。

### 1. `result_traced` 無視と無条件 `__mimoid_dup`

`crates/mimoid-ir/src/mssa.rs:217-221` の `SsaInst::AllocThunk` は `result_traced: bool` を保持しており、`mssa.rs:1548, 1580, 2170` が `expr_result_val_type(value).may_be_heap_ptr()` からこの値を設定している。
しかし、3 つのバックエンドはすべて `result_traced: _` としてこのフィールドを破棄し、`eval_mask = 2` をハードコードしている。

- `crates/mimoid-native/src/aarch64.rs:6219-6242`: `result_traced: _`（`:6222`）で無視し、`[thunk + 24]` に定数 `2`（`:6239-6240`）を書き込んでいる。
- `crates/mimoid-native/src/x86_64.rs:6456-6480`: `result_traced: _`（`:6459`）で無視し、`[thunk + 24]` に定数 `2`（`:6477-6478`）を書き込んでいる。
- `crates/mimoid-wasm/src/wasm.rs:7252-7309`: `result_traced: _`（`:7255`）で無視し、`[thunk + 24]` に定数 `2`（`:7299-7300`）を書き込んでいる。

`__mimoid_force`（`aarch64.rs:2124-2133, 2397, 2404-2408`、`x86_64.rs:2208-2216, 2456, 2463-2469`、`wasm.rs:2596-2607, 2911-2917, 2952-2960`）は評価後に `eval_mask` を `[cur + 12]` へ保存し、`eval_mask != 0` であれば必ず `__mimoid_dup` を呼ぶ。
そのため、スカラー値をキャッシュしたサンクを強制するたびにも `__mimoid_dup` が呼ばれ、さらにセル解放時の `__mimoid_free_cell`（`aarch64.rs:1645-1686`、`x86_64.rs:1693-1737`、`wasm.rs:2084-2112`）も `[thunk + 12] = 2` を見て不要な子検査へ入っている。

### 2. 二重セルサンクと循環サンクの不滅化

`crates/mimoid-ir/src/mssa.rs:1479-1554` では、非 WHNF の `Blackhole` サンクごとに 2 段階の生成を行っている。
`outline_blackhole_closure`（`:1479-1534`）が捕捉変数に加えてダミー引数 `"__thunk_unit"`（`:1510-1511`）を取る関数 `__mimoid_thunk_N` と `SsaInst::MakeClosure`（セル 1）を生成し、続く `emit_alloc_blackhole_thunk`（`:1536-1554`）が 32 バイトの `SsaInst::AllocThunk`（セル 2）を確保してクロージャポインタを `[thunk + 16]` に格納する。

また、自己参照を含む循環サンク（`mssa.rs:1573-1591` および循環 `LetRec` の `:2158-2175`）は、`AllocThunk { closure: zero }` に対して `MakeImmortal`（`rc = i32::MAX`）を発行し、後から `StoreField` で `[thunk_cell + 16]` にクロージャを埋め込んでいる。
`peghs_direct` `nat_opt` では `AllocThunk` が `18,322` 件、`MakeClosure` が `32,819` 件生成されていた。

### 3. 全関数アダプタ生成と `_mimoid_dispatch`

`crates/mimoid-native/src/lib.rs:880-886` および `crates/mimoid-wasm/src/wasm.rs:457-463` は、その関数が実際にクロージャとしてエスケープするか否かを調べず、`!params.is_empty()` を満たす全関数に対して `__mimoid_adapter_N` を生成している。
`libpeghs_direct_opt.a`（`.text = 24,646,416 B`、`50,685` シンボル）の計測では、アダプタが `24,931` シンボル、`1,366,480 B`（`1.37 MB`）を占め、`peghs_direct_opt.wasm` では総計 `50,672` 関数および Element セクション `74.8 KB` が生成された。

さらに、ネイティブの `emit_closure_dispatch`（`aarch64.rs:4240-4269`、`x86_64.rs:4449-4485`）は 24,931 本の分岐テーブル `__mimoid_dispatch` を経由して間接呼び出しを行っており、`peghs_direct parse 3` の実行時アクティブサンプルのうち `_mimoid_dispatch` が `4.22%`（`157 / 3,718`）を消費していた。
なお、`aarch64.rs:633-676`、`x86_64.rs:691-751`、`macho.rs:157-180`、および `elf.rs:660-705` を確認したところ、`RelocTarget::Func` は `Call26`/`Jump26`/`CallRel32`/`JmpRel32` では実装済みである一方、`.o` 出力側の `Aarch64AdrpAddPage21` と `X86LeaRipRel32` では `RelocTarget::Func(_) => continue` として未対応であった。

### 4. `profile_native_object` の帰属バグ

`crates/mimoid-native/src/lib.rs:1209-1226` の `profile_native_object` は、`:1210-1217` で `__mimoid_adapter_*` と `__mimoid_bounce_adapter_*` を `adapter` へ分類した後、`:1218-1219` で `name.starts_with("__mimoid_") || name.starts_with("___mimoid_")` に一致する全シンボルを `categories.runtime_or_entry` へ加算している。
しかし、`outline_blackhole_closure`（`mssa.rs:1502`）が生成するユーザーサンク関数は `__mimoid_thunk_<id>` という名前を持つため、`libpeghs_direct_opt.a` では `18,355` シンボル / `15,844,660 B`（`.text` の `64.3%`）が誤って `runtime_or_entry` として計上されていた。
修正前の生データでは、純粋ランタイム本体と `__mimoid_thunk_*` の正確な内訳バイト数は未分離である（未確認）。

## 実装すること

### 1. `result_traced` の反映と不要 `__mimoid_dup` 廃止

`AllocThunk`（および統合後の単一セルサンク命令）において、ネイティブ（`aarch64.rs`、`x86_64.rs`）および Wasm（`wasm.rs`）が無視していた `result_traced` フラグを正しくサンクヘッダへ反映させる。
`result_traced == false` のスカラー結果サンクでは、`__mimoid_force` がキャッシュ値を読み出す際および評価完了直後に `__mimoid_dup` を呼ばない（`eval_mask = 0`）。
同様に、`__mimoid_free_cell` も `THUNK_STATE_EVALUATED` 解放時に `result_traced == false` ならキャッシュスロット（オフセット `+24`）への `__mimoid_drop` を行わない。

### 2. 単一セルサンクへの統合と循環サンクの不滅化方針

二重セル（`MakeClosure` + `AllocThunk`）とダミー引数 `__thunk_unit` を廃止し、サンク本体と捕捉環境を 1 個のヒープセル `[rc, tag/state/result_traced, direct_code_ptr, captures...]` へ統合する。

- **IR およびバックエンド表現**: `SsaInst::AllocThunk` を捕捉環境を直接保持する単一セル表現（`captures: Vec<VReg>` および `func: String` または `code_ptr` 対象関数名、`result_traced: bool`、`cap_non_ptr_mask: u32`）へ変更し、`MakeClosure` への依存を断つ。
- **サンク関数 ABI**: `outline_blackhole_closure`（`mssa.rs:1479-1534`）が生成する `__mimoid_thunk_N` は `__thunk_unit` および捕捉パラメータ列を廃止し、`__mimoid_thunk_N(thunk_ptr: i64) -> i64` の単一引数を受け取り、関数先頭で `[thunk_ptr + 24 + i * 8]` から捕捉値を読み出す（`SsaInst::LoadField { index: i + 1 }` 相当または専用命令）。
- **メモリレイアウトとサイズ**: セルサイズは `max(32, 24 + captures.len() * 8)` バイトとする（捕捉数 `0` でもキャッシュ結果スロット `[+24..+32]` のため最小 32 バイトを確保する）。
- **未評価時（`THUNK_STATE_UNFORCED = 0`）**: `[+0]` `rc`（4B）、`[+4]` `TAG_THUNK`（4B）、`[+8]` `state = 0`（4B）、`[+12]` packed `meta`（`result_traced` ビット、`cap_count` 等、4B）、`[+16]` `direct_code_ptr`（ネイティブでは 64 ビット関数アドレス、Wasm では 32 ビットテーブルインデックス、8B）、`[+24 + i*8]` 捕捉値 `captures[i]` を保持する。
- **評価中（`THUNK_STATE_EVALUATING / BLACKHOLE = 1`）**: `__mimoid_force` は `[+16]` から `direct_code_ptr` をロードした後に（`MultiThread` では `[+16]` へ `owner_tid` を書き込んでから）`direct_code_ptr(thunk_ptr)` を呼び出し、反復的サンク連鎖（`pending_head` スタッキング）は返り値が再び `TAG_THUNK` であった評価完了後にのみ `[+24]` へ退避することで捕捉値読み出しとの競合を避ける。
- **評価完了時（`THUNK_STATE_EVALUATED = 2`）**: 返り値（WHNF）を得た後に、`captures`（`[+24 + i*8]`）のポインタ候補要素をすべて `__mimoid_drop` して解放し、`[+24]` へ結果値を書き、`[+12]` の `cap_count` を `0` に更新し、`[+8]` を `THUNK_STATE_EVALUATED` に更新する（例外やメータリング中断時のロールバックでは `MultiThread` 側でスタック退避した `direct_code_ptr` を `[+16]` へ戻してから `THUNK_STATE_UNFORCED` へ戻す）。
- **未評価解放時**: `THUNK_STATE_UNFORCED` のまま `rc` が `0` になった場合、`__mimoid_free_cell` は `[+12]` の `cap_count`（および非ポインタマスク）に従って `[+24 + i*8]` の捕捉値をドロップし、単一セルをフリーリストへ返す。
- **循環およびブラックホールサンクの不滅化方針**:
  1. 自己参照を含まない通常の非循環サンクは `rc = 1` で確保し、決して `MakeImmortal` を発行しない。
  2. `lower_let_thunk_binding`（`mssa.rs:1573-1591`）および循環 `LetRec`（`mssa.rs:2165-2175`）で自己参照ノットを結ぶ循環サンクは、参照カウントの循環によるリークまたは早期解放を防ぐため、本 ADR でも単一セル上で `MakeImmortal`（`rc = i32::MAX`）を明示的に維持する。
  3. 循環サンクの初期化では、まず `MakeImmortal` を付けた単一セルを `direct_code_ptr` 付きで確保し、そのセルのポインタを環境に束縛した上で、`StoreField` で `[cell + 24 + i*8]` に捕捉値（自己参照を含む）を書き込む。
  4. 循環サンクであっても WHNF へ評価完了した時点では捕捉スロット `[+24 + i*8]` をドロップし（自己参照自体は `rc == i32::MAX` のため `__mimoid_drop` が O(1) でスキップし、それ以外の一時捕捉値だけを解放する）、評価前の巨大な中間環境の永続保持を防ぐ。

### 3. エスケープ限定アダプタ生成と直接間接呼び出し

全関数に対する `__mimoid_adapter_N` 生成と `_mimoid_dispatch` を廃止し、真にエスケープする関数だけを対象にする。

- **エスケープ関数の収集**: `NativeFuncLookup::from_program`（`crates/mimoid-native/src/lib.rs:864-930`）および Wasm 側の対応箇所（`crates/mimoid-wasm/src/wasm.rs:452-505`）で、関数本体内の `SsaInst::MakeClosure { func, .. }` が参照するターゲット関数（およびその `step_func` と `returns_bounce` ターゲット）の集合 `escaping_closure_targets` を収集し、`SsaInst::Call` のみで呼ばれる関数や単一セルサンク専用の `__mimoid_thunk_*` にはクロージャアダプタを生成しない。
- **ネイティブ直接呼び出し**: `aarch64.rs` と `x86_64.rs` において、`MakeClosure` は整数 `fn_id` の代わりに `__mimoid_adapter_K` の直接関数ポインタを `[clo + 16]` へ格納し（`step_ptr` を用いる場合は `[clo + 24]` へ格納し捕捉配列を 8 バイト後ろへずらすか 64 ビットスロットを割り当てる）、`__mimoid_apply1` と `__mimoid_apply1_step` がレジスタ間接分岐を直接実行することで `emit_closure_dispatch`（`__mimoid_dispatch`）を廃止する。
- **ネイティブ再配置対応**: `macho.rs:157-180`、`elf.rs:660-705`、`coff.rs`、および `linker/input.rs` で `Aarch64AdrpAddPage21` と `X86LeaRipRel32` が `RelocTarget::Func(name)` を再配置できるようにし、静的 0 捕捉クロージャ（`lib.rs:1120-1146` の `RodataPool`）については ASLR 下の読み取り専用セクションへの制約を避けるため `.data` 配置と 64 ビット絶対アドレス再配置（または初回初期化ヘルパー）へ移行して `fn_id` テーブル依存をなくす。
- **Wasm `call_indirect` テーブルの分離維持**: Wasm では関数ポインタを数値アドレスとして直接 `call` できないため、`table 0`（`funcref` テーブル）と `call_indirect` を維持した上で、テーブル登録対象を次の 3 種のみに限定して非エスケープ直接呼び出し関数を完全に除外する。
  1. エスケープクロージャ用の `__mimoid_adapter_K`（シグネチャ `(i64, i64) -> i64`）
  2. バウンス用の `__mimoid_bounce_adapter_K`（シグネチャ `(i64) -> i64`）
  3. 単一セルサンク用の `__mimoid_thunk_*` 関数（シグネチャ `(i64) -> i64`、アダプタを介さず直接 `table 0` へ登録し、`__mimoid_force` から `call_indirect` する）

### 4. `profile_native_object` のシンボル帰属修正

`crates/mimoid-ir/src/profiler.rs:146-152, 439, 569-571` の `NativeSymbolCategories` に第 6 カテゴリ `thunk: NativeSymbolCategoryStats` を追加する。
`crates/mimoid-native/src/lib.rs:1209-1226` の `profile_native_object` で、`name.starts_with("__mimoid_") || name.starts_with("___mimoid_")` の判定（`:1218`）より前に `name.starts_with("__mimoid_thunk_") || name.starts_with("___mimoid_thunk_")` を判定し、`categories.thunk` へ計上する。
これにより `runtime_or_entry` には純粋なランタイム関数とエントリポイントだけが残る。

## 実装しないこと

- インライン参照カウント（`__mimoid_dup` と `__mimoid_drop` の高速パス展開）やタグ付き即値の導入は `ADR 0149` 予定の範囲とし、本 ADR では行わない。
- Perceus 所有権解析、`_hcon` 撤廃、および `DropReuse` 改善は `ADR 0146` 予定の範囲とする。
- `mCore` の需要解析と正格化によるサンク数そのものの削減は `ADR 0148` 予定の範囲とする。
- 循環サンクに対する参照カウント循環検出器（cycle collector）の導入は行わず、循環サンクの不滅化方針を明示的に採用して限定する。
- `emit_bounce_dispatch`（バウンスアダプタ側）のレイアウト変更は、今回の主要ボトルネックである通常クロージャアダプタ（24,931 件）と分離して必要最小限にとどめる。

## 型とデータ構造

`crates/mimoid-ir/src/mssa.rs` の `SsaInst::AllocThunk` と、単一セルサンクおよびプロファイラ集計構造体の定義は次のとおりである。

```rust
// crates/mimoid-ir/src/mssa.rs
pub enum SsaInst {
    // ...
    AllocThunk {
        dst: VReg,
        func: String,
        captures: Vec<VReg>,
        result_traced: bool,
    },
    // ...
}
```

単一セルサンクのメモリレイアウト（オフセット単位はバイト、最小 32 バイト、8 バイト境界整列）は次のとおりである。

```text
+0  [u32] rc              (1 以上、循環サンクは i32::MAX)
+4  [u32] tag             (TAG_THUNK = 0x5448_4E4B)
+8  [u32] state           (0=UNFORCED, 1=EVALUATING/BLACKHOLE, 2=EVALUATED)
+12 [u32] meta            (bit 31: result_traced, bits 0..30: cap_count; EVALUATED 時は cap_count=0)
+16 [u64] code_or_tid     (UNFORCED: direct_code_ptr / wasm_table_idx; MultiThread EVALUATING: owner_tid)
+24 [u64] slot0           (UNFORCED: captures[0] または予約; EVALUATED: cached_result; 連鎖時: pending_head)
+32 [u64] captures[1..]   (cap_count >= 2 の場合の残余捕捉値)
```

`crates/mimoid-ir/src/profiler.rs` の `NativeSymbolCategories` は次の 6 カテゴリへ拡張する。

```rust
pub struct NativeSymbolCategories {
    pub runtime_or_entry: NativeSymbolCategoryStats,
    pub thunk: NativeSymbolCategoryStats,
    pub adapter: NativeSymbolCategoryStats,
    pub direct_rec: NativeSymbolCategoryStats,
    pub cps_tramp: NativeSymbolCategoryStats,
    pub user: NativeSymbolCategoryStats,
}
```

## 不変条件

- `I1`: `result_traced == false` のサンクを評価および再強制したとき、`__mimoid_dup` は一切呼ばれず、解放時の `__mimoid_free_cell` もキャッシュ結果スロットに対して `__mimoid_drop` を呼ばない。
- `I2`: 非循環の遅延サンク（`AllocThunk`）は `MakeClosure` および `__thunk_unit` を生成せず単一セルのみを確保し、評価後は捕捉値を解放して `rc = 0` 到達時にセル自体をフリーリストへ回収する。
- `I3`: 循環サンク（自己参照 `LetThunk` および循環 `LetRec`）は単一セルとして `MakeImmortal` で確保され、評価完了後の参照時はキャッシュされた WHNF を返し、評価中の自己突入（ブラックホール）時は設定に従い `NATIVE_ERR_CYCLIC_THUNK` またはトラップを発生させる。
- `I4`: 非エスケープ関数（`MakeClosure` および `step_func` で参照されない関数）には `__mimoid_adapter_N` が生成されず、Wasm `funcref` テーブルにも登録されない。
- `I5`: ネイティブのクロージャ適用は `_mimoid_dispatch` を経由せず直接関数ポインタで呼び出され、部分適用と全適用およびトランプライン（`ApplyClosureStep`）の計算結果が変更前と一致する。
- `I6`: `profile_native_object` は `__mimoid_thunk_*`（および Mach-O の `___mimoid_thunk_*`）シンボルを `runtime_or_entry` ではなく `thunk` カテゴリへ計上し、全カテゴリのバイト総和は `.text` サイズと一致する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| スカラー `Int` を返すサンクを 100 回強制するプログラム | 2 回目以降の強制で `__mimoid_dup` が 0 回であり、解放時も結果をドロップしない | I1, I2 |
| ヒープ構築子（`Cons` 等）を返すサンクを複数回強制するプログラム | `result_traced = true` に従い強制ごとに結果の RC が正しく増減しリークしない | I1, I2 |
| 捕捉変数が `0` 個のサンク | 最小 32 バイトセルを確保し、評価後にキャッシュ結果が `+24` に書き込まれる | I2 |
| 捕捉変数が `N >= 1` 個の非循環サンク（自由変数がヒープオブジェクト） | 評価完了後に捕捉オブジェクトの RC が解放され、サンク解放時にセルが回収される | I2 |
| `let x = 1 : x` 等の自己参照循環サンク | 単一セルで循環確保され、`take 10 x` が正常終了し、無限再帰サンク `let y = y + 1` は循環エラーとなる | I3 |
| 直接 `Call` のみで呼ばれる 100 個の関数と `MakeClosure` で渡される 1 個の関数 | `__mimoid_adapter_*` が 1 個のみ生成され、Wasm Element テーブルも最小件数となる | I4 |
| 多引数部分適用および `MultiThread` でのサンク競合強制 | ネイティブ（AArch64/x86_64）および Wasm 双方で正しい計算値とデータ競合なしのキャッシュを返す | I3, I5 |
| `__mimoid_thunk_0`、`__mimoid_adapter_0`、`__mimoid_drop`、`main` を含む `NativeObject` | `profile_native_object` が `thunk` に `__mimoid_thunk_0` を計上し、`runtime_or_entry` へ混入させない | I6 |

## 受けいれ条件

- `A1`: `aarch64.rs`、`x86_64.rs`、および `wasm.rs` が単一セルサンク、`result_traced` 反映、エスケープ限定アダプタ生成、およびネイティブ直接呼び出し（`_mimoid_dispatch` 撤廃）を実装する。
- `A2`: `profile_native_object` および `NativeSymbolCategories` が `thunk` カテゴリを分離計上し、JSON とテキスト出力を更新する。
- `A3`: `I1` から `I6` を確かめる新規テスト（`adr0145_i*` 命名規約）および既存の全テストスイート（Haskell、Koka、OCaml、Idris2、Scala3、Emet、マルチスレッドサンク、および `mimoid-native` テスト）、`cargo fmt --check`、ならびに `cargo clippy --all-targets -- -D warnings` がすべて通過する。
- `A4`: 【推定効果の実測検証】`peghs_direct` と `micro.hs` で以下を計測し、`docs/benchmarks/` に記録する。
  - `AllocThunk` + サンク用 `MakeClosure` の二重確保解消（実測根拠: `AllocThunk = 18,322`）。
  - アダプタシンボル数および `.text` / Wasm Element セクションの削減（実測根拠: 現状 `24,931` シンボル / `1.37 MB`、Wasm `74.8 KB`）。
  - 実行時 `/usr/bin/sample` における `__mimoid_dup`（現状 `6.11%` / `8.04%`）および `_mimoid_dispatch`（現状 `4.22%`）の削減幅（削減量は推定）。
  - `profile_native_object` 修正後の `runtime_or_entry` 対 `thunk` の正確なバイト内訳。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0145_i<番号>_` または `adr0145_a<番号>_` で始める。
IR テストは `crates/mimoid-ir/tests/adr0145.rs`、ネイティブテストは `crates/mimoid-native/tests/adr0145.rs`、Wasm テストは `crates/mimoid-wasm/tests/adr0145.rs`、E2E テストは `languages/haskell/tests/adr0145.rs` に配置する。

1. `adr0145_i1_scalar_thunk_force_skips_dup_and_drop`: スカラー `Int` を返す単一セルサンクを複数回強制し、ネイティブと Wasm の双方で結果の `__mimoid_dup` 呼び出しが行われず、解放時にも結果スロットへ `__mimoid_drop` を行わないことを検証する。
2. `adr0145_i2_single_cell_thunk_releases_captures_and_cell`: ヒープ構築子を捕捉する 0 個および複数捕捉の非循環サンクを評価および解放し、評価直後に捕捉オブジェクトが解放され、サンク自体の解放時に単一セルがリークせず回収されること（`heap_in_use == 0`）を検証する。
3. `adr0145_i3_cyclic_and_blackhole_thunk_semantics`: 自己参照データノット（`let xs = 1 : xs`）が単一セル不滅化で正常に構築および強制でき、ブラックホール循環サンク（`let y = y + 1`）が `NATIVE_ERR_CYCLIC_THUNK`（および Wasm 循環エラー）を返すことを検証する。
4. `adr0145_i3_multithread_single_cell_thunk_race`: `ConcurrencyMode::MultiThread` において複数スレッドが単一セルサンクを同時に強制しても `owner_tid` と `direct_code_ptr` の書き戻しおよびキャッシュ公開が競合せず、捕捉値が 1 回だけ解放されることを検証する。
5. `adr0145_i4_escape_only_adapters_omit_direct_functions`: 直接 `Call` のみを受ける関数群と `MakeClosure` 対象関数を含む `SsaProgram` で、非エスケープ関数に対する `__mimoid_adapter_*` シンボルおよび Wasm Element エントリが生成されないことを検証する。
6. `adr0145_i5_direct_closure_call_partial_and_trampoline`: 多引数部分適用、`ClosureFlags`、および `ApplyClosureStep` を含むクロージャ呼び出しが `_mimoid_dispatch` なしでネイティブ（AArch64 / x86_64）と Wasm 双方で正しく動作することを検証する。
7. `adr0145_i6_profile_native_object_classifies_thunks`: `__mimoid_thunk_0` と `___mimoid_thunk_1` を含む `NativeObject` に対して `profile_native_object` がこれらを `categories.thunk` へ計上し、`categories.runtime_or_entry` へ誤計上しないことを検証する。
8. 手動計測（`A4`）: `peghs_direct` と `micro.hs` をビルドおよび実行し、アダプタ数、バイナリサイズ、`profile_native_object` 内訳、および `/usr/bin/sample` プロファイルの前後比較を記録する。

## トレードオフ

### 利点

- サンク 1 個あたりのヒープ確保回数が 2 回から 1 回へ半減し、評価時の `MakeClosure` 解放（`__mimoid_drop` + `_mimoid_free_cell`）、`__mimoid_apply1`、`_mimoid_dispatch`、およびアダプタ呼び出しがすべて消滅する（削減率は実測待ちの推定）。
- `result_traced = false` のスカラーサンクで `__mimoid_dup` 呼び出しが不要になり、実行時オーバーヘッド（`__mimoid_dup` が `micro` 6.11%、`peghs_direct` 8.04% の一部）が削減される。
- `24,931` 個のアダプタ（`1.37 MB`）と `_mimoid_dispatch` 分岐表の大半が削減され、コードサイズ、命令キャッシュ効率、および Wasm バイナリサイズが改善する。
- `profile_native_object` がランタイム本体とサンクを分離するため、今後の最適化効果測定が正確になる。

### リスクと緩和策

- `MultiThread` モードでは単一セルの `[+16]` スロットを `direct_code_ptr` と `owner_tid` で共用するため、評価中に例外またはメータリング中断が発生した際のロールバック経路（`has_exceptions` および `StructuredError`）で、スタックフレームに退避した `direct_code_ptr` を必ず復元するテスト（`I3`）を設ける。
- エスケープ関数の収集漏れがあると実行時の不正ジャンプや Wasm `call_indirect` トラップを引き起こすため、ネイティブおよび Wasm 双方のコード生成器で `MakeClosure` と `step_func` の参照先がアダプタ集合に含まれない場合はコンパイル時 `LowerError` として即座に失敗させる。
- 静的 0 捕捉クロージャを `.rodata` から `.data` の 64 ビット再配置へ移す際は ELF、Mach-O、COFF、および内蔵リンカの全フォーマットで `RelocTarget::Func` 再配置の一貫性が必要になるため、`crates/mimoid-native` の全オブジェクトフォーマットテストと E2E テストで網羅的に検証する。

## 参考文献

- [IR、最適化、ランタイム、アーキテクチャおよびホットスポット監査（2026-12-19）](../research/2026-12-19-ir-architecture-and-hotspot-audit.md)
- [ADR 0095](0095-multithreaded-concurrent-runtime.md)（マルチスレッド共有ランタイムの前提確認用、参照のみ）
- `tett23/mimoid` コミット `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`: `crates/mimoid-ir/src/{mssa.rs,profiler.rs}`、`crates/mimoid-native/src/{lib.rs,aarch64.rs,x86_64.rs,macho.rs,elf.rs}`、`crates/mimoid-wasm/src/wasm.rs`
- `tett23/peg-hs` コミット `4ced2f077a70662ae7c5ee6ae9340bb416e0f51a`: `PegHsEntryDirect.hs`
- `dotfiles ADR 0124`（不変条件、受けいれ条件、およびテスト名の規則）
