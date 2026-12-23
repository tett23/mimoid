# ADR 0159: ネイティブ `__mimoid_is_string` の複数アリーナ所属判定

Status: superseded [{"part":"ライブラリの割り当てを使う実行形式で、アリーナだけをたどること","by":["docs/adr/0222-allocate-large-blocks-from-spans.md"],"kind":"replace"},{"part":"実行形式の文字列の判定で、アリーナだけをたどること","by":["docs/adr/0239-reclaim-values-in-native-executables.md"],"kind":"replace"}]

## 文脈

`tett23/emet ADR 0128` の統合テスト（`tests/adr0128.rs:302-305`）では、`x86_64-unknown-linux-gnu` 上で `main :: String` を返すと、ヒープ確保された文字列が 10 進の整数ポインタとして出力される不具合が回避されている。
この不具合は、`mimoid-native` の `as_exe == true` 経路において、`__mimoid_is_string` が単一の `[heap_base, heap_cur)` 範囲しか検査しないことに起因する。
Linux の `mmap` が 2 個目のアリーナを 1 個目のアリーナより低位アドレスへ確保すると、`heap_cur < heap_base` となり検査区間が空になるため、ヒープ上の全文字列が整数として誤判定される。

逆に、2 個目のアリーナが 1 個目のアリーナより高位アドレスへ確保された場合にも、別の破綻が生じる。
`[heap_base, heap_cur)` の区間は、割り当てられていないアリーナ間の隙間を含む。
そのため、戻り値の整数がその隙間のアドレスに偶然一致すると、`__mimoid_is_string` は `[val + 4]` のタグ読み出しへ進み、`SIGSEGV` を引き起こす。

そこで本 ADR（ベースコミット `1fe50aa6c59d8130ee20992625966e399d09c92c`）は、`as_exe == true` 経路のアリーナ確保を `DATA_OFF_ARENA_HEAD` の侵入型連結リストへ記録し、`__mimoid_is_string` が各アリーナの割当済み区間を符号なし比較で正確に走査する設計を定める。
あわせて、複数アリーナ確保後の `__mimoid_reset_heap` が `HEAP_CUR` を別アリーナの `HEAP_END` と組み合わせて破壊しないよう、リセット処理の整合性を確保する。

## 調査した事項

`tett23/mimoid` `1fe50aa6c59d8130ee20992625966e399d09c92c` において、`crates/mimoid-native/src/` および `crates/mimoid-wasm/src/wasm/entry.rs` を調査して確かめた事実は次のとおりである。

### 1. `as_exe` の適用範囲

`crates/mimoid-native/src/lib.rs:1302,1310,1333,1371,1401` によれば、`as_exe` が `true` になる出力形式はターゲットごとに異なる。
`Aarch64AppleDarwin` では `EmitKind::Auto` と `EmitKind::Exe` のみで `as_exe` が `true` になり、`EmitKind::SharedLib` では `false` になる。
一方、`Aarch64UnknownLinuxGnu`、`X86_64UnknownLinuxGnu`、`X86_64UnknownLinuxMusl`、`X86_64PcWindowsGnu`、および `X86_64PcWindowsMsvc` では、`EmitKind::Auto`、`EmitKind::Exe`、および `EmitKind::SharedLib` のすべてで `as_exe` が `true` になる。

### 2. `as_exe` バンプアロケータと `DATA_OFF_ARENA_HEAD` の未使用

`crates/mimoid-native/src/x86_64.rs:1343-1419` および `crates/mimoid-native/src/aarch64.rs:1298-1377` の `as_exe == true` 経路は、`DATA_OFF_HEAP_BASE`（オフセット `0`）、`DATA_OFF_HEAP_CUR`（オフセット `8`）、および `DATA_OFF_HEAP_END`（オフセット `16`）の 3 フィールドだけを用いる。
高速経路の比較（`x86_64.rs:1355` の `Cc::G`、`aarch64.rs:1309` の `Cond::Gt`）は符号付き比較になっている。
低速経路（`slow` ラベル）は `chunk = max(size, 16 * 1024 * 1024)` を Linux では `__NR_mmap`、Darwin では `_mmap`、Windows では `VirtualAlloc` で確保する。

低速経路は `DATA_OFF_HEAP_BASE` を初回確保時のみ設定し（`x86_64.rs:1394-1399`、`aarch64.rs:1352-1359`）、2 回目以降は `DATA_OFF_HEAP_CUR` と `DATA_OFF_HEAP_END` を新しいアリーナの値で上書きする。
このとき、旧アリーナの先頭アドレスとサイズはいずれの領域にも記録されず、`DATA_OFF_ARENA_HEAD`（`crates/mimoid-native/src/lib.rs:967`、オフセット `120`）は `as_exe == true` 経路では未使用のままである。

一方、`!as_exe` のライブラリ経路（`is_linux_lib` および `is_darwin_lib`）は、すでに `DATA_OFF_ARENA_HEAD` を侵入型単方向連結リストとして使用している（`x86_64.rs:1178-1183`、`aarch64.rs:1134-1139`）。
その先頭 16 バイトは `[prev_arena: u64, arena_bytes: u64]` のレイアウトである。

### 3. `__mimoid_is_string` の判定欠陥と呼び出し箇所

`__mimoid_is_string` の定義は `x86_64.rs:1422-1475` および `aarch64.rs:1380-1425` にあり、呼び出し箇所はエントリポイントの `x86_64.rs:4607`（SysV）、`x86_64.rs:4723`（Windows）、および `aarch64.rs:4351` の 3 箇所だけである。
`as_exe == true` 分岐（`x86_64.rs:1450-1461`、`aarch64.rs:1404-1413`）は、`heap_base == 0` の場合に `0` を返し、続いて `heap_base <= val` かつ `val + 16 <= heap_cur` を検査する。

この検査には三つの欠陥がある。
第一に、`heap_base` が初回アリーナ先頭で固定され `heap_cur` が最新アリーナのカーソルを指すため、2 個目以降のアリーナが低位アドレスに配置されると区間が空になる。
第二に、高位アドレスに配置された場合はアリーナ間の未マップ領域や閉じたアリーナの未割当末尾を区間内に含み、任意の整数が `[val + 4]` を参照して `SIGSEGV` する恐れがある。
第三に、比較命令が符号付き（`x86_64.rs:1457,1461` の `Cc::L` と `Cc::G`、`aarch64.rs:1410,1413` の `Cond::Lt` と `Cond::Gt`）であり、64 ビットアドレスおよび負の整数に対して正しくない。

なお、`DATA_OFF_HEAP_MIN`（オフセット `88`）および `DATA_OFF_HEAP_MAX`（オフセット `96`）は `has_thunks || has_mut_ops` のときにしか更新されず（`x86_64.rs:3494-3518`、`aarch64.rs:3337-3356`）、読み出し箇所は存在しない。
また、[ADR 0053](0053-uniform-representation-for-values-in-untyped-positions.md)（41 行目、158 行目）は、この最小と最大の範囲が未割当の隙間を含むことを既に記録している。

### 4. `__mimoid_reset_heap` と外部インポート

`as_exe == true` かつ `is_library || metering_active` のときに生成される `__mimoid_reset_heap`（`x86_64.rs:2925-2933`、`aarch64.rs:2813-2821`）は、`DATA_OFF_HEAP_CUR` に `DATA_OFF_HEAP_BASE` を書き戻すだけで、`DATA_OFF_HEAP_END` を更新しない。
複数アリーナ確保後にこれを呼ぶと、`HEAP_CUR` は 1 個目のアリーナを指し、`HEAP_END` は最新のアリーナを指す不整合状態になる。

外部インポートについて、`x86_64.rs:932,947` は Windows の `as_exe == true` で `VirtualFree` をすでにインポートしている。
Linux は `__NR_munmap`（`x86_64` は `11`、`aarch64` は `215`）を直接システムコールで発行できる。
一方、Darwin の `as_exe == true`（`aarch64.rs:872-885`）は `_mmap` のみをインポートし、`_munmap` はインポートしていない（`!as_exe` の `aarch64.rs:889` ではインポートしている）。

### 5. `emit_exe_entry` の末尾改行パリティ確認

`tett23/emet ADR 0118` に関する過去の記録で言及されたネイティブ `1770 B` と Wasm `1769 B` の差について、現行コードの `main :: String` 出力処理を確認した。
`aarch64.rs:4356-4368`、`x86_64.rs:4613-4628`、`x86_64.rs:4729-4753`、および `crates/mimoid-wasm/src/wasm/entry.rs:132-198`（`EntrySink::WasiP1` と `EntrySink::Component` の両方）はいずれも、`TAG_STRING` ペイロードの直後に単一の改行 `\n`（バイト値 `10`）を書き出している。
また、現行の `tett23/emet` リポジトリの `docs/` および `tests/` を `rg` で検索したが、`1769` と `1770` のバイト差を記録した箇所は見つからなかった。
したがって、末尾改行の挙動は現行の `mimoid` ではネイティブと Wasm で一致しており、変更不要と判断した。

## 実装すること

### 1. `as_exe` バンプアロケータのアリーナ連結リスト記録

`crates/mimoid-native/src/x86_64.rs:1343-1419` および `crates/mimoid-native/src/aarch64.rs:1298-1377` の `as_exe == true` 経路において、確保した各アリーナを `DATA_OFF_ARENA_HEAD`（オフセット `120`）の単方向連結リストへ登録する。
各アリーナの先頭 32 バイトをヘッダ（下の「型とデータ構造」を参照）として確保し、呼び出し元へ返す領域は `arena + 32` から開始する。

高速経路（現在のアリーナから切り出す経路）の追加命令は設けず、上限比較のみ符号付きから符号なし（`x86_64.rs:1355` を `Cc::A`、`aarch64.rs:1309` を `Cond::Hi`）へ変更する。
低速経路（`slow` ラベル）では次の手順を実行する。

1. 既存の `DATA_OFF_ARENA_HEAD` が非ゼロであれば、`[old_head + 16]`（`used_end`）へ現在の `DATA_OFF_HEAP_CUR` を保存し、旧アリーナの割当済み末尾を確定する。
2. `size.checked_add(32)` 相当の符号なしオーバーフロー検査を行ったうえで、`chunk = max(size + 32, 16 * 1024 * 1024)` をターゲットの OS API（Linux `__NR_mmap`、Darwin `_mmap`、Windows `VirtualAlloc`）で確保する。
3. `[new_arena + 0] = old_head`、`[new_arena + 8] = chunk`、`[new_arena + 16] = 0`、`[new_arena + 24] = 0` を初期化する。
4. `DATA_OFF_ARENA_HEAD = new_arena`、`DATA_OFF_HEAP_CUR = new_arena + 32 + size`、`DATA_OFF_HEAP_END = new_arena + chunk` を更新し、`DATA_OFF_HEAP_BASE` が `0` の場合のみ `new_arena` を書き込む。
5. `new_arena + 32` を戻り値として返す。

### 2. `__mimoid_is_string` の複数アリーナ所属判定

`x86_64.rs:1450-1461` および `aarch64.rs:1404-1413` の `as_exe == true` 分岐を、`DATA_OFF_ARENA_HEAD` を辿るループへ置き換える。
この関数はプログラム終了時に最大 1 回しか呼ばれないため、アリーナ数に対する線形走査で十分である。

各アリーナ `arena` について、次の条件をすべて符号なし演算で検査する。

```text
head = DATA_OFF_ARENA_HEAD
cur = head
while cur != 0:
  start = cur + 32
  end = (cur == head) ? DATA_OFF_HEAP_CUR : [cur + 16]
  if end >= start && (end - start) >= 16:
    if val >= start && (val - start) <= (end - start - 16):
      goto check_tag
  cur = [cur + 0]
return 0
```

`val - start <= end - start - 16` の形を用いることで、`val + 16` が 64 ビット境界を越えて折り返す入力や、負の 64 ビット整数を誤判定しない。
また、閉じたアリーナでは `[cur + 16]`（`used_end`）、先頭アリーナでは `DATA_OFF_HEAP_CUR` を上限とするため、アリーナ間の未マップ領域だけでなく、アリーナ内の未割当末尾への誤参照も防げる。
なお、既存の `rodata` 範囲検査（`x86_64.rs:1438-1449`、`aarch64.rs:1393-1403`）はそのまま維持し、`check_tag` 以降は変更しない。

### 3. `as_exe` 経路の `__mimoid_reset_heap` 整合化

`is_library || metering_active` の条件で生成される `as_exe == true` 経路の `__mimoid_reset_heap`（`x86_64.rs:2925-2933`、`aarch64.rs:2813-2821`）を、`DATA_OFF_ARENA_HEAD` を先頭から解放して全管理フィールドを `0` にリセットする処理へ変更する。
Linux では `__NR_munmap(arena, arena_bytes)`（`x86_64` は `11`、`aarch64` は `215`）、Windows では既にインポート済みの `VirtualFree(arena, 0, 0x8000)`（`MEM_RELEASE`）を用いる。
Darwin の `as_exe == true` では、`is_library || metering_active` の場合に限り `aarch64.rs:881-885`（および `emit_entry` 分岐 `aarch64.rs:872-879`）で `_munmap` をインポートし、`_munmap(arena, arena_bytes)` を呼ぶ。
解放後、`DATA_OFF_HEAP_BASE`、`DATA_OFF_HEAP_CUR`、`DATA_OFF_HEAP_END`、`DATA_OFF_ARENA_HEAD`、`DATA_OFF_HEAP_USED`、および `DATA_OFF_ERR` をすべて `0` に戻す。

## 実装しないこと

- `!as_exe` 経路（`Obj`、`StaticLib`、および Darwin `SharedLib`）の `__mimoid_is_string` 検査（`val >= 0x10000`）は、外部の `calloc` 由来のポインタを含む可能性があるため変更しない。
- `emit_exe_entry`（`x86_64.rs`、`aarch64.rs`）および `crates/mimoid-wasm/src/wasm/entry.rs` の末尾改行 `\n` 出力は、両バックエンドで既に一致しているため変更しない。
- `DATA_OFF_HEAP_MIN` および `DATA_OFF_HEAP_MAX` の削除や更新条件の変更は行わない。
- `as_exe` の低速経路における `mmap` または `VirtualAlloc` の失敗時エラー処理追加は、本 ADR の範囲外とする。
- タグ付きポインタや NaN ボクシングなど、値表現全体の変更は行わない。

## 型とデータ構造

`as_exe == true` 経路が確保する各アリーナの先頭 32 バイトヘッダを次のとおり定める。
先頭 16 バイト（オフセット `+0` と `+8`）は `is_freelist_lib` のヘッダと一致させる。

| オフセット | サイズ | 名前 | 意味 |
| --- | --- | --- | --- |
| `+0` | `8` バイト (`u64`) | `prev_arena` | 直前に確保されたアリーナの先頭アドレス（最古アリーナでは `0`） |
| `+8` | `8` バイト (`u64`) | `arena_bytes` | `mmap` または `VirtualAlloc` へ渡したマップサイズ（16 MiB 以上） |
| `+16` | `8` バイト (`u64`) | `used_end` | アリーナを閉じて新アリーナへ切り替えるときに保存する `DATA_OFF_HEAP_CUR`（先頭アリーナでは未使用で `0`） |
| `+24` | `8` バイト (`u64`) | `reserved` | 16 バイト整列を維持するための予約領域（`0`） |

`NATIVE_DATA_SIZE`（`crates/mimoid-native/src/lib.rs:970`、`200` バイト）および既存オフセット定数の配置は変更しない。

## 不変条件

- I1: `as_exe == true` 経路で確保された 1 個目から N 個目までの任意のアリーナに属する `TAG_STRING` オブジェクト `val` は、アリーナ同士のアドレス高低関係によらず、`__mimoid_is_string(val) == 1` を返す。
- I2: いかなるアリーナの割当済み区間 `[arena + 32, end)`（`end` は先頭アリーナなら `DATA_OFF_HEAP_CUR`、閉じたアリーナなら `[arena + 16]`）にも `rodata` にも属さない 8 バイト整列値 `val` は、未マップ領域へのメモリアクセスを起こさず `__mimoid_is_string(val) == 0` を返す。
- I3: `__mimoid_is_string(val)` の区間判定はすべての境界で符号なし 64 ビット演算を用い、`val` が `u64::MAX - 7` や負の 64 ビット整数であっても算術オーバーフローや誤分類を起こさない。
- I4: `as_exe == true` かつ `DATA_OFF_ARENA_HEAD` 連結リストに 2 個以上のアリーナが存在する状態で `__mimoid_reset_heap()` を呼んだ後、管理フィールド（`HEAP_BASE`、`HEAP_CUR`、`HEAP_END`、`ARENA_HEAD`、`HEAP_USED`、`ERR`）がすべて `0` になり、直後の文字列確保と `__mimoid_is_string` 判定が正常に機能する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| アリーナ未確保（`ARENA_HEAD == 0`）で非 `rodata` の 8 バイト整列値 `val` | メモリアクセスせず `0` を返す | I2 |
| 単一アリーナの先頭ペイロード `val = arena + 32`（`TAG_STRING`、`used = 16`） | `1` を返す | I1 |
| 単一アリーナで `used == 16` のとき `val = arena + 32 + 8`（末尾まで 8 バイトのみ） | タグを読まず `0` を返す | I2, I3 |
| 2 個目アリーナが 1 個目アリーナより低位アドレスに配置された状態で 1 個目と 2 個目それぞれの文字列 | 両方とも `1` を返す | I1 |
| 2 個目アリーナが 1 個目アリーナより高位アドレスに配置された状態で、2 つのアリーナ間の未マップ隙間にある 8 バイト整列値 | クラッシュせず `0` を返す | I2 |
| 閉じた 1 個目アリーナの未割当末尾 `[used_end, arena + arena_bytes)` 内にある 8 バイト整列値 | `0` を返す | I2 |
| `val = 0xFFFF_FFFF_FFFF_FFF8`（`val + 16` がオーバーフローする値）および `val = 0x8000_0000_0000_0000` | クラッシュせず `0` を返す | I3 |
| `size > 16 MiB` の単一確保で作られたアリーナ上の文字列 | `1` を返す | I1 |
| 2 個以上のアリーナ確保後に `__mimoid_reset_heap()` を実行し、再度文字列を確保して `__mimoid_is_string` を呼ぶ | 全管理フィールドが `0` へ戻り、再確保後の文字列が `1` を返す | I4 |

## 受けいれ条件

- A1: `x86_64.rs` と `aarch64.rs` の双方で `as_exe == true` アリーナ確保が 32 バイトヘッダと `DATA_OFF_ARENA_HEAD` 連結リストを更新し、`__mimoid_is_string` が符号なし演算で全アリーナの `[arena + 32, end)` を走査する。
- A2: `crates/mimoid-native/tests/adr0159.rs` のテスト群が、複数アリーナ（低位配置と高位配置の双方、隙間値、未割当末尾、巨大確保、および 64 ビット境界値）と `__mimoid_reset_heap` 後の再確保を検証して通過する。
- A3: `as_exe == true` の Linux（`x86_64` と `aarch64`）、Darwin（`aarch64`）、および Windows（`x86_64`）のオブジェクト生成コードにおいて、必要なインポート（`_munmap` や `VirtualFree`）が過不足なく維持される。
- A4: 通常の `EmitKind::Exe`（`!is_library && !metering_active`）における Darwin の `LC_LOAD_DYLIB` インポート集合に不要な `_munmap` が増えない。

## テスト設計

`crates/mimoid-native/tests/adr0159.rs` を新規作成し、次のテストを追加する。

- `adr0159_i1_multi_arena_strings_detected_regardless_of_address_order`: `EmitKind::Exe` で `16 MiB` を超える総量の文字列またはダミー配列を確保して 2 個目と 3 個目のアリーナを生成し、1 個目および最終アリーナ上の `TAG_STRING` を `main` から返して生文字列（10 進ポインタではないこと）が出力されることを検証する。
  あわせて、低位配置と高位配置の双方を確実に踏むため、`__mimoid_is_string` を直接または小さなヘルパー経由で呼ぶテストで、合成した 2 アリーナ連結リスト（低位配置、高位配置、および `> 16 MiB` の単一アリーナ）を検証する。
- `adr0159_i2_gap_and_unallocated_tail_return_zero`: 2 個のアリーナが非連続に並んだ状態で、アリーナ間の隙間アドレス、閉じたアリーナの `[used_end, arena + arena_bytes)` 内アドレス、先頭アリーナの `[heap_cur, heap_end)` 内アドレス、および `used == 16` での `arena + 32 + 8` がすべて `0` を返すことを検証する。
- `adr0159_i3_unsigned_bounds_and_overflow_safe`: `val = 0xFFFF_FFFF_FFFF_FFF8`、`0x8000_0000_0000_0000`、および `0` がクラッシュせず `0` を返すこと、また生成した機械語に符号付き比較命令が混入していないことを検証する。
- `adr0159_i4_a3_a4_reset_heap_clears_multi_arena_and_darwin_imports`: `is_library` または `metering_active` の `as_exe` 出力で 2 個以上のアリーナ確保後に `__mimoid_reset_heap()` を呼び、再確保した文字列が正しく判定されること、および通常の Darwin `EmitKind::Exe` の `extern_imports` に `_munmap` が含まれないことを検証する。

## トレードオフ

第一の代替案である `DATA_OFF_HEAP_MIN` と `DATA_OFF_HEAP_MAX` の再利用（または `min(heap_base, new_arena)` と `max(heap_end, new_arena + chunk)` の保持）は採用しない。
この案はアリーナ間の未マップ隙間を常に含むため、整数値が隙間へ落ちたときに `SIGSEGV` を防げない。

第二の代替案である、アリーナの `(start, end)` ペアを別配列で管理する案は採用しない。
配列自身の確保と再確保の管理が必要になり複雑さが増すため、アリーナ先頭 32 バイトを連結リストとして使う方が `is_freelist_lib` と整合し、追加のヒープ確保も不要である。

第三の代替案である、`used_end` を持たず `arena_bytes` だけを使う 16 バイトヘッダ案は採用しない。
閉じたアリーナの末尾にある未割当領域を除外できなくなるため、16 バイト多いだけの 32 バイトヘッダで正確な `used_end` を保持し、かつ `+0` と `+8` を `is_freelist_lib` とそろえる方が安全である。

## 参考文献

- [ADR 0053: 型の分からない位置の値を一様な表現にして、整数をポインタと取り違えない](0053-uniform-representation-for-values-in-untyped-positions.md)
- [ADR 0099: ネイティブのライブラリ出力（.o と .a）から calloc と free の libc 依存を除く](0099-remove-calloc-free-libc-imports-from-native-libraries.md)
- [ADR 0106: Darwin !as_exe 向けフリーリスト、閉じた単型データ型のアンボクシング伝播、および純粋数値ループへの自動 SIMD 拡張](0106-runtime-freelist-unboxing-and-simd-expansion.md)
- [ADR 0122: Windows ターゲット（x86_64-pc-windows-gnu / x86_64-pc-windows-msvc）と CI、リリース、夜間検証の追加](0122-windows-target-ci-release-and-nightly.md)
- `tett23/mimoid` `1fe50aa6c59d8130ee20992625966e399d09c92c`: `crates/mimoid-native/src/lib.rs:952-975,1302,1310,1333,1371,1401`、`crates/mimoid-native/src/x86_64.rs:925-950,1178-1183,1343-1475,2925-2933,3494-3518,4607,4723`、`crates/mimoid-native/src/aarch64.rs:868-892,1134-1139,1298-1425,2813-2821,3337-3356,4351`、`crates/mimoid-wasm/src/wasm/entry.rs:132-198`
- `tett23/emet`: `tests/adr0128.rs:302-305`、`docs/adr/0118-peg-hs-core-packages-e2e-integration.md`
