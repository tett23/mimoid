# Lean の公理と定理の依存関係（循環の回収）

- Lean のバージョン: `Lean (version 4.7.0, aarch64-apple-darwin, commit 6fce8f7d5cd1, Release)`
- 範囲: `formal/CycleCollection.lean`（名前空間 `Mimoid.CycleCollection`）
- 更新した日付: `2026-12-23`

32 個の定理と補題は、全て証明を終えている。
`sorry` は無く、独自の公理も無い。
Lean 4.7.0 の `#print axioms` で、どの定理も `sorryAx` に依存しないことを確かめた。

## 公理の一覧

独自の公理は置いていない。
証明が使うのは、Lean の標準の公理 `propext`、`Quot.sound`、`Classical.choice` だけである。
参照の数が合うこと（`WellCounted`）と、回収を始める時点の条件（`SafeStart`）は、公理ではなく、定理の仮定である。

## モジュールの依存図

範囲のモジュールは `formal/CycleCollection.lean` だけで、ほかの Lean のファイルを import しない。

```mermaid
flowchart TB
  m1["Mimoid.CycleCollection"]
```

## モジュールごとの節

### `Mimoid.CycleCollection`

#### 目的

このモジュールは、[ADR 0209](adr/0209-reclaim-cyclic-lazy-values.md) の回収が、生きている値を解放せず、使われなくなった循環を全て解放することを示す。
モデルは二つに分かれる。
`Snapshot` は、回収が始まった時のヒープを表し、健全性と完全性を扱う。
`Heap` は、プログラムが動く間のヒープの形を表し、完全性の前提になる不変条件 I10 が保たれることを扱う。

#### 結論の定理

| 定理 | 場所 | 示すこと | なぜ要るか | 依存する標準の公理 |
| --- | --- | --- | --- | --- |
| `arrived_le_count` | `formal/CycleCollection.lean:167` | 届いた辺の数は、参照の数を超えない | 検査用のビルドが確かめる I2 の関係は、正しいヒープでは破れない | `Classical.choice`、`propext`、`Quot.sound` |
| `outside_reference_is_live` | `formal/CycleCollection.lean:184` | 記録の外からの参照があるセルは、生きているとされる | レジスターとスタックの値が持つセルを、手順 2 が残す | `Classical.choice`、`propext`、`Quot.sound` |
| `reachable_from_root_is_live` | `formal/CycleCollection.lean:207` | 数えた参照から届き、記録したセルは、生きているとされる | 健全性の中心になる | `Classical.choice`、`propext`、`Quot.sound` |
| `freed_is_unused` | `formal/CycleCollection.lean:220` | 後で使う値を解放しない（健全性） | I9 の下で I2 を保証する | `Classical.choice`、`propext`、`Quot.sound` |
| `freed_is_closed` | `formal/CycleCollection.lean:227` | 残るセルは、解放したセルを指さない | 解放の後に、ぶら下がった参照が残らない | `Classical.choice`、`propext`、`Quot.sound` |
| `garbage_is_freed` | `formal/CycleCollection.lean:262` | 使われなくなったセルを、一度の回収で全て解放する（完全性） | I3 を保証する | `Classical.choice`、`propext`、`Quot.sound` |
| `make_keeps_covered` | `formal/CycleCollection.lean:383` | セルを新しく作っても、I10 が保たれる | プログラムの一歩ごとの保存 | なし |
| `patch_keeps_covered` | `formal/CycleCollection.lean:406` | 候補の欄を埋めても、I10 が保たれる | プログラムの一歩ごとの保存 | `propext`、`Quot.sound` |
| `update_keeps_covered` | `formal/CycleCollection.lean:450` | サンクに結果を書き込んでも、I10 が保たれる | プログラムの一歩ごとの保存 | `propext`、`Quot.sound` |
| `collect_keeps_covered` | `formal/CycleCollection.lean:496` | 候補の役を移す回収の後も、I10 が保たれる | 手順 4 が要る理由を示す | `Classical.choice`、`propext`、`Quot.sound` |
| `covered_gives_cycles_covered` | `formal/CycleCollection.lean:552` | I10 から、どの循環も記録されることが出る | `garbage_is_freed` の仮定 `CyclesCovered` を導く | なし |

#### 補題

| 補題 | 場所 | 示すこと | 依存する標準の公理 |
| --- | --- | --- | --- |
| `Reach.trans` | `formal/CycleCollection.lean:30` | 到達は推移する | なし |
| `Reach.head` | `formal/CycleCollection.lean:36` | 辺を先頭に足しても到達する | なし |
| `Reach.mono` | `formal/CycleCollection.lean:39` | 辺を増やしても到達は残る | なし |
| `Reach.cases_head` | `formal/CycleCollection.lean:45` | 到達を最初の一歩で分ける | なし |
| `total_cons` | `formal/CycleCollection.lean:55` | 和の展開 | なし |
| `total_le` | `formal/CycleCollection.lean:58` | 項ごとの大小から和の大小が出る | なし |
| `total_lt` | `formal/CycleCollection.lean:66` | 一つの項が真に小さければ、和も真に小さい | `propext`、`Classical.choice`、`Quot.sound` |
| `exists_of_total_lt` | `formal/CycleCollection.lean:80` | 和が真に小さければ、真に小さい項がある | `propext`、`Classical.choice`、`Quot.sound` |
| `total_zero` | `formal/CycleCollection.lean:91` | 0 の和は 0 | なし |
| `back_forever_has_cycle` | `formal/CycleCollection.lean:97` | 有限個のセルを限りなくさかのぼると、循環に当たる | なし |
| `recorded_cell` | `formal/CycleCollection.lean:175` | 記録したセルは、ヒープのセルである | なし |
| `garbage_back` | `formal/CycleCollection.lean:232` | ごみを指すセルは、ごみである | なし |
| `garbage_extern` | `formal/CycleCollection.lean:236` | ごみには、辺でない参照が無い | なし |
| `garbage_is_recorded` | `formal/CycleCollection.lean:239` | ごみは全て、手順 1 で記録される | `Classical.choice`、`propext`、`Quot.sound` |
| `mem_snoc` | `formal/CycleCollection.lean:300` | 末尾に足したリストの要素を分ける | なし |
| `walk_append` | `formal/CycleCollection.lean:310` | 歩道の末尾に辺を足す | なし |
| `walk_mono` | `formal/CycleCollection.lean:315` | 辺を増やしても歩道は残る | なし |
| `walk_split` | `formal/CycleCollection.lean:323` | 歩道を、途中のセルで二つに分ける | なし |
| `walk_of_reach` | `formal/CycleCollection.lean:342` | 辺と到達から歩道を作る | なし |
| `closed_walk_enters` | `formal/CycleCollection.lean:354` | 閉じた歩道のセルには、入る辺がある | なし |
| `held_is_covered` | `formal/CycleCollection.lean:420` | サンクの評価が持つ値から、そのサンクに戻る道には、候補から届くセルがある | なし |

#### 主要な定義

| 定義 | 場所 | 中身 |
| --- | --- | --- |
| `Snapshot` | `formal/CycleCollection.lean:11` | 回収が始まった時のヒープ。セル、辺の数、参照の数、辺でない参照の数、評価の途中、候補 |
| `WellCounted` | `formal/CycleCollection.lean:131` | 参照の数が、辺の数と、辺でない参照の数の和に等しい |
| `Root` | `formal/CycleCollection.lean:138` | 辺でない参照を持つか、評価の途中のセル |
| `SafeStart` | `formal/CycleCollection.lean:141` | 後で使う値は全て、数えた参照から届く（I9） |
| `Recorded` | `formal/CycleCollection.lean:145` | 候補から届くセル（手順 1） |
| `arrived` | `formal/CycleCollection.lean:148` | 記録したセルから届いた辺の数 |
| `Live` | `formal/CycleCollection.lean:152` | 手順 2 が生きているとするセル |
| `Freed` | `formal/CycleCollection.lean:157` | 記録したが、生きていないセル（手順 3） |
| `Garbage` | `formal/CycleCollection.lean:159` | どの数えた参照からも届かないセル |
| `CyclesCovered` | `formal/CycleCollection.lean:163` | どの循環も記録される |
| `Heap` | `formal/CycleCollection.lean:284` | プログラムが動く間のヒープの形。辺、変わらない辺、候補 |
| `Within` | `formal/CycleCollection.lean:298` | セルの集合の中に限った辺 |
| `Walk` | `formal/CycleCollection.lean:293` | 一つ以上の辺を通る歩道 |
| `Covered` | `formal/CycleCollection.lean:365` | どの循環にも、候補から変わらない辺で届くセルがある（I10 の強い形） |
| `Held` | `formal/CycleCollection.lean:371` | サンクの評価が持ちうる値 |
| `Updates` | `formal/CycleCollection.lean:377` | サンクの欄を、結果への一つの辺に置き換える |
| `Plain` | `formal/CycleCollection.lean:492` | 候補に入らない辺 |

#### 定理の図

実線は、矢印の先の定理が、元の定理を使うことを表す。
到達と和の展開の、どこでも使う補題（`Reach.*`、`total_cons`、`mem_snoc`）は省いた。

```mermaid
flowchart TB
  arrived_le_count["arrived_le_count"]
  outside_reference_is_live["outside_reference_is_live"]
  reachable_from_root_is_live["reachable_from_root_is_live"]
  freed_is_unused["freed_is_unused"]
  freed_is_closed["freed_is_closed"]
  garbage_is_freed["garbage_is_freed"]
  make_keeps_covered["make_keeps_covered"]
  patch_keeps_covered["patch_keeps_covered"]
  update_keeps_covered["update_keeps_covered"]
  collect_keeps_covered["collect_keeps_covered"]
  covered_gives_cycles_covered["covered_gives_cycles_covered"]
  total_le["total_le"]
  total_lt["total_lt"]
  exists_of_total_lt["exists_of_total_lt"]
  total_zero["total_zero"]
  back_forever_has_cycle["back_forever_has_cycle"]
  recorded_cell["recorded_cell"]
  garbage_back["garbage_back"]
  garbage_extern["garbage_extern"]
  garbage_is_recorded["garbage_is_recorded"]
  walk_append["walk_append"]
  walk_mono["walk_mono"]
  walk_split["walk_split"]
  walk_of_reach["walk_of_reach"]
  closed_walk_enters["closed_walk_enters"]
  held_is_covered["held_is_covered"]
  total_le --> arrived_le_count
  total_le --> outside_reference_is_live
  total_lt --> outside_reference_is_live
  recorded_cell --> outside_reference_is_live
  outside_reference_is_live --> reachable_from_root_is_live
  reachable_from_root_is_live --> freed_is_unused
  outside_reference_is_live --> freed_is_closed
  exists_of_total_lt --> garbage_is_freed
  garbage_back --> garbage_is_freed
  garbage_extern --> garbage_is_freed
  garbage_is_recorded --> garbage_is_freed
  walk_mono --> make_keeps_covered
  closed_walk_enters --> make_keeps_covered
  walk_mono --> patch_keeps_covered
  walk_mono --> update_keeps_covered
  walk_split --> update_keeps_covered
  held_is_covered --> update_keeps_covered
  walk_mono --> collect_keeps_covered
  walk_split --> collect_keeps_covered
  walk_mono --> covered_gives_cycles_covered
  walk_split --> covered_gives_cycles_covered
  walk_of_reach --> covered_gives_cycles_covered
  total_le --> total_lt
  exists_of_total_lt --> garbage_is_recorded
  total_zero --> garbage_is_recorded
  back_forever_has_cycle --> garbage_is_recorded
  garbage_back --> garbage_is_recorded
  garbage_extern --> garbage_is_recorded
  walk_append --> walk_of_reach
  walk_split --> closed_walk_enters
  walk_of_reach --> held_is_covered
```

## `sorry` の位置と感染

`sorry` は無い。
`scripts/ci/check-formal.sh` が、CI のたびに確かめる。

## 未確認の範囲

- 生成したコードが、モデルの仮定 `WellCounted` と `SafeStart` を満たすことは、証明していない。`languages/haskell/tests/adr0209.rs` と `crates/mimoid-ir/tests/adr0209.rs` の I9 の試験で確かめる。
- 回収の手順の実装（`crates/mimoid-ir/src/cycle_rt.rs`）が、モデルの `Freed` と同じセルを選ぶことは、同じファイルの単体試験で確かめる。証明はしていない。
- 書き換えられるセル（`IORef` など）と、スレッドの交代は、モデルに含めない。止まっているスレッドが持つ参照は、`Snapshot` の `extern` に入る。
