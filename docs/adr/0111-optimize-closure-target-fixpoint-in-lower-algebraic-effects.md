# ADR 0111: `lower_algebraic_effects` のクロージャ捕捉解析をワークリスト化し固定点計算を高速化する

Status: accepted-pending

## 文脈

[tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md) において、`mimoid` のローカル `main`（`c71b9f2`、[ADR 0104](0104-general-perceus-rc-and-closure-drop.md)〜0110 反映済み）を用いて `Emet.mcor`（約 2.47 MB）を静的ライブラリへコンパイルしたところ、`build_script_build` に `10m 14s` を要した。
`c71b9f2` 以前の `0bf5713` では全体ビルドが `2m 43s` で完了していたこと、およびビルド中の `sample` 採取結果の全 823 サンプルが `mimoid_ir::mcore::lower_algebraic_effects` 内の `compute_fn_closure_targets`（`crates/mimoid-ir/src/mcore.rs:1931-1942`）に滞留していたことから、この遅延はエフェクト解析の固定点計算にある。

`emet` の CI 全体の目標予算（`300s`）に収めるためには、意味解析の結果を 1 ビットも変えずに `compute_fn_closure_targets` の計算量とヒープ確保を削減する必要がある。
そこで本 ADR は、`compute_fn_closure_targets` の固定点ループをワークリスト駆動とバッファ再利用へ改め、大規模モジュールでも `lower_algebraic_effects` が短時間で収束する設計を定める。

## 調査した事項

`crates/mimoid-ir/src/mcore.rs`（1444–1452 行目、1845–1968 行目）を調査し、計算量が増大する以下の一次事実を確認した。

- `lower_algebraic_effects`（`crates/mimoid-ir/src/mcore.rs:1449-1452`）は `program_has_effects(program)` が真のとき `analyze_program_effects(program)` を呼び出し、1967 行目で `compute_fn_closure_targets(program, &fn_syms)` を実行する。
- `compute_fn_closure_targets`（`crates/mimoid-ir/src/mcore.rs:1893-1947`）は、`n = fn_syms.len()` 個の全関数について `loop` 内で毎回先頭から末尾まで総当たりしている。
- 各反復の各関数 `fid` において、`fn_calls[fid]` の全呼び出し先 `cid` に対し `tmp_set` のコピーと `union_with` を行っている。
- さらに 1931–1942 行目では、`!env_closures[fid].is_empty()` を満たす関数ごとに毎回 `let mut t_ret_union = BitSet::with_bits(n);` を新しくヒープ確保したうえで、`env_closures[fid].iter()` の全要素 `tid` について `ret_closures[tid]` との和集合を計算している。
- 関数数 `n` が数千規模のパーサや標準ライブラリを含むプログラムでは、1 回の反復で多数の `BitSet` 確保と `O(n^2)` 回の走査が発生し、固定点収束までの反復回数と掛け合わさって 10 分以上を消費する。

## 実装すること

### 1. 逆依存辺の構築とワークリスト駆動の固定点更新

`compute_fn_closure_targets`（`crates/mimoid-ir/src/mcore.rs:1845-1950`）の総当たり `loop` を、変更が伝播する関数だけを処理するワークリストアルゴリズムへ置き換える。

- 初期収集ループ（1852–1889 行目）の直後、各関数の `fn_calls[fid]` から逆向き呼び出し辺 `callers_of[cid]`（`cid` を呼ぶ `fid` の重複なし一覧）を構築する。
- また、`ret_closures[tid]` が更新されたときに `env_closures[fid]`（1931–1942 行目）へ再伝播できるよう、各関数 `fid` が `env_closures[fid]` 経由で依存する非空の `ret_closures` を追跡する逆依存集合 `ret_dependents[tid]` を管理する（または `t_ret_union` 計算時に初めて参照した `tid` へ `fid` を登録する）。
- 初期状態で呼び出し辺・捕捉・戻りクロージャのいずれかを持つ関数を `VecDeque<usize>` のワークリストと重複防止ビット集合 `in_queue: BitSet` へ投入し、ポップした関数 `fid` についてのみ伝播処理を実行する。
- 伝播により `env_closures[cid]` または `flow_closures[cid]` が増えた場合は `cid` を、`ret_closures[cid]` が増えた場合は `cid` と `callers_of[cid]` と `ret_dependents[cid]` をワークリストへ追加する。

### 2. `t_ret_union` の再利用と空集合・既処理のスキップ

- ループ内部の `let mut t_ret_union = BitSet::with_bits(n);`（1932 行目）をループ外へ移動して 1 回だけ確保し、使用前に `t_ret_union.clear()` で再利用する。
- `env_closures[fid]` の各 `tid` に対する走査では、`ret_closures[tid].is_empty()` が真の要素を即座にスキップし、非空 `ret_closures` が一つも存在しない場合は `union_with` を呼ばない。
- `fn_calls[fid]` 内の `caller_flow_nonempty = !flow_closures[fid].is_empty()` や `is_scalar_non_closure_expr(&f.body)` の判定は、毎回式木を再走査せず関数ごとの不変フラグ `body_can_return_closure: Vec<bool>` として初期ループで前計算する。

## 実装しないこと

- `compute_fn_closure_targets` が返す `Vec<BitSet>` の意味論（過近似を含む健全性規則）の緩和や簡略化。
- `program_has_effects` や `lower_algebraic_effects` の呼び出し条件そのものの変更。
- `BitSet` の内部データ構造（固定長 `Vec<u64>` ビット配列）の疎集合表現への全面置換。

## 不変条件

- I1: 任意の `CoreProgram` と `SymTable` に対し、ワークリスト版 `compute_fn_closure_targets` が返す `Vec<BitSet>` は、従来の全関数総当たり固定点計算とすべての関数・すべてのビット位置で完全に一致する。
- I2: `env_closures`、`flow_closures`、および `ret_closures` の初期集合が空であるプログラム、または `ret_closures` がすべて空のプログラムに対し、ワークリスト版 `compute_fn_closure_targets` は反復を 1 回以内で終了し、`t_ret_union` の余分なヒープ確保を行わない。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 関数数 0 またはクロージャ・呼び出し無しの `CoreProgram` | 全要素空の `Vec<BitSet>` を即座に返す | I1, I2 |
| 1 関数内で局所クロージャを生成し呼び出す単一関数 | 自関数のビットのみを含む結果を返す | I1 |
| `A -> B -> C` の間接引数渡しと戻りクロージャ返却を含む相互再帰群 | 総当たり固定点版と全ビット一致する | I1 |
| 多数の無関係関数と少数のエフェクト関数を含む大規模 `CoreProgram`（1,000 関数以上） | 総当たり版と全ビット一致し、`compute_fn_closure_targets` 単体が数倍以上高速に収束する | I1, I2 |

## 受けいれ条件

- A1: `crates/mimoid-ir` およびリポジトリルートで `cargo test --locked --all-targets` が通過する。
- A2: [tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md) の `Emet.mcor`（約 2.47 MB）を本 ADR 適用後の `mimoid` でコンパイルした際、`lower_algebraic_effects` の所要時間が `c71b9f2` 計測値（`10m 14s` の大部分）から大幅に短縮され、`emet` の CI 予算 `300s` を阻害しない。

## テスト設計

- `crates/mimoid-ir/src/mcore.rs` の単体テストに、`adr0111_i1_worklist_matches_exhaustive_closure_targets` を追加し、相互再帰・高階クロージャ返却・不透明引数を含む合成 `CoreProgram` 群について、ワークリスト版と参照用総当たり版の全ビット一致を検証する。
- `crates/mimoid-ir/src/mcore.rs` の単体テストに、`adr0111_i2_empty_and_large_sparse_programs_terminate_quickly` を追加し、空集合および 1,000 関数規模の疎な関数グラフに対する結果一致と高速収束を検証する。

## トレードオフ

- ワークリストと逆依存集合 `callers_of` / `ret_dependents` を構築する初期コスト（`O(V + E)`）が増えるが、数千関数規模での反復総当たり（`O(I * V * E)`）を回避できるため全体時間は大幅に短縮される。
- ビット集合の比較・差分伝播をさらに細かくする（前回伝播済みビットとの差分だけ送る）方式は実装が複雑になるため、まず関数単位のワークリスト化と `BitSet` 再利用を採用し、不足があれば別 ADR で拡張する。

## 参考文献

- [tett23/emet ADR 0071](https://github.com/tett23/emet/blob/main/docs/adr/0071-embed-the-parser-compiled-by-mimoid.md)
- [ADR 0104: 汎用 Perceus 参照カウント挿入とクロージャ捕捉領域の解放](0104-general-perceus-rc-and-closure-drop.md)
