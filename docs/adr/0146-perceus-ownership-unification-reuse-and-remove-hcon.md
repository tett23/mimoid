# ADR 0146: Perceus 所有権と借用解析の単一化と再利用条件および _hcon 偽装の撤廃

Status: accepted-pending

## 文脈

`tett23/mimoid`（計測基準コミット `1fafeaa57e43611f8b6bb12fc3139afc0b2e3807`）の実行時プロファイルでは、参照カウント（RC）、ヒープ確保、解放、およびサンク強制のランタイム関数が CPU 時間を支配している。
`docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md` の実測では、純粋なランタイム記号の self 比率が `micro_sample` で `77.47%`、`peghs_direct parse 3` で `62.71%` に達した。
一方、コンストラクタセルの再利用（`reuse_allocs`）は `micro` で `0` 件、`peghs_direct` 最適化時で `42` 件（非最適化時 `72` 件より悪化）にとどまり、`/usr/bin/sample` の reuse 系記号のサンプルはいずれも `0` であった。

この性能劣化は、Haskell フロントエンド、mCore、および mSSA にまたがる四つの構造的欠陥が相互に干渉しているために起きている。
第一に、mSSA が矛盾する二つの所有権および借用不動点解析（`insert_shared_dups` と `propagate_owned_params`）を型推論の前後で別々に実行している。
第二に、mSSA の共有追跡が不健全であるため、Haskell フロントエンドがコンストラクタ確保を `_hcon` `LetRec` で偽装する回避策（`wrapped_con`）を置いている。
第三に、Haskell フロントエンドの `let_strict` が無条件に `Purity::MutOrHostEffect` を刻印し、純粋式とみなされるべき束縛の DCE や例外削減を止めている。
第四に、`is_scrutinee_reused` がフィールド取り出し（`field_from`）由来の検査対象を無条件に再利用対象から外している。

本 ADR は、mSSA の所有権、借用、一意性、および再利用の解析を型推論後の単一パイプラインへ統合し、共有健全性を保証した上で `_hcon` 偽装、`let_strict` の `MutOrHostEffect` 汚染、および `field_from` の一律抑止を撤廃する設計を定める。

## 調査した事項

### 1. 二重の所有権と借用の不動点とパス順序の逆転

`crates/mimoid-ir/src/mssa.rs:609-629` のパス順序は、依存関係の向きが逆転している。
`lower_to_ssa_profiled_with_worklist_and_simd` は、まず `insert_shared_dups`（`611` 行目）を実行し、次に `analyze_uniqueness_and_branchless_reuse`（`616` 行目）を実行し、その後に `infer_vreg_types`（`620` 行目）、`insert_uniform_boxing`（`621` 行目）、および `insert_perceus_rc`（`623` 行目）を実行する。

```
現在: lower_func (DropReuse 配置 + 初期 borrowed_params)
        -> insert_shared_dups (第 1 不動点: Dup 挿入)
        -> analyze_uniqueness_and_branchless_reuse (Dup により一意性喪失)
        -> infer_vreg_types -> insert_uniform_boxing
        -> insert_perceus_rc -> propagate_owned_params (第 2 不動点)
                             -> TailCall 非拡張呼び出し先ループ (第 3 調整)
```

`insert_shared_dups`（`mssa.rs:2268-2409`）は、型推論と `propagate_owned_params` より前に実行され、独自の `consumed` 不動点（`2269-2320` 行目）と `BTreeSet` 生存解析（`2324-2377` 行目）を計算する。
同関数は `SsaInst::Call` のみを見て、呼び出し後に生存する引数または同一呼び出し内で重複する消費引数へ `SsaInst::Dup` を挿入する（`2385-2395` 行目）。
しかし、この時点では `SsaTerm::TailCall` への `Dup` 挿入を行わず（`2385` 行目は `Call` のみ対象）、さらに `infer_vreg_types` 前のためスカラー値にも `Dup` を差し込む。

その結果、直後の `analyze_uniqueness_and_branchless_reuse`（`mssa.rs:9317-9620`）が機能しなくなる。
`step_uniqueness_inst`（`mssa.rs:9264-9314`）は `SsaInst::Dup` を見た瞬間に `unique.remove(*src)` を実行し（`9291` 行目）、`AllocCon`、`AllocReuse`、および `Copy` 以外の一般命令でも入出力の一意性をすべて破棄する（`9305-9312` 行目）。
さらに、`insert_perceus_rc`（`mssa.rs:9079-9221`）は内部で二度目の所有権不動点である `propagate_owned_params`（`9099` 行目、定義 `8954-9075` 行目）を回し、その後に非展開 `TailCall` 向けの借用解除ループ（`9132-9191` 行目）と二度目の `BTreeSet` 生存解析 `compute_liveness`（`9224-9262` 行目）を実行する。

### 2. 共有健全性の欠陥と `_hcon` `LetRec` 偽装

`languages/haskell/src/lower.rs:883-900` の `con` 関数は、フィールドが非空の構築子をすべて `LetRec` で包んでいる。
具体的には、`CON_TMP`（`"_hcon"`）を `CycleMode::Blackhole` で束縛し、本体を `Var("_hcon")` とする式を生成する。
ソースコメント（`883-885` 行目）が明記するとおり、この偽装はバックエンドの再利用が共有（sharing）を正しく数えず、一意でないセルを破壊する問題を回避するために導入された。

この回避策に合わせて、`wrapped_con`（`lower.rs:903-913`）が定義され、`force`（`lower.rs:915-918`）と `is_atomic`（`lower.rs:939`）に専用のバイパス分岐が置かれている。
実測では `peghs_direct` の `nat_opt.err` に `_hcon` が `26,116` 箇所存在する。
`simplify_core`（`crates/mimoid-ir/src/mcore.rs:9482-9502`）が `LetRec` の単一非再帰束縛の伝播と DCE を行わないため、`_hcon` は `Case` 式の既知構築子畳み込みと `contains_matching_alloc`（`mssa.rs:2411-2428`）を広範囲に阻害している。

同時に、mSSA 側の共有と再利用の結合部には実際に不健全性が残っている。
第一に、`DropReuse` と `AllocReuse { guaranteed_unique: false }` は `lower_func` 段階の AST 走査（`mssa.rs:1189,2216-2263,2669-2682,2862`）で挿入されるため、後の `propagate_owned_params` による借用契約変更や CFG 変形と整合しない。
第二に、`insert_perceus_rc_in_func`（`mssa.rs:8684-8688`）は、`LoadField` に対して `!reused_in_block[bi].contains(src)` のときだけ `Dup` を入れ、`dst` が生存していない（`!la.contains(&dst)`）場合は何も発行しない。
しかし、`aarch64.rs:5997-6016` が示すとおり、実行時の `DropReuse` は `rc == 1` の場合に旧セルの他のフィールドを `Drop` せずにトークンを返すため、`LoadField` で取り出されない、あるいは生存しない RC 管理フィールドが `AllocReuse` の上書き（`6038` 行目）でリークする経路や、`LoadField` と別ブロックの `DropReuse` で共有が抜ける経路を防ぐ保証がない。

### 3. `let_strict` の `MutOrHostEffect` 汚染と `delay_strict`

`languages/haskell/src/lower.rs:3780-3787` の `let_strict` は、すべての正格束縛に `purity: Some(Purity::MutOrHostEffect)` を無条件で付与している。
`let_strict` は `wrap`（`lower.rs:1050`）および正格パターン変換（`1998`, `2116`, `2792`, `3433`, `3512-3514`, `3722`, `3769` 行目）から呼ばれる。
さらに [ADR 0143](0143-fix-strict-record-fields-and-dotted-ctor-lookup.md) で使われている `delay_strict`（`lower.rs:1765-1778`）は、`is_atomic(&e) && !matches!(e, E::Var(_))` が偽のとき（既知の WHNF である変数 `E::Var(_)` を含む）に `Bind { strict: true, pure: false, value: force(e) }` を発行するため、`wrap` 経由で `let_strict` の `MutOrHostEffect` 汚染をさらに広げる。

この汚染は mCore と mSSA の双方で最適化を破壊している。
`simplify_core`（`mcore.rs:9444-9451`）は `purity == Purity::MutOrHostEffect` を維持するため、純粋な式でも `eff_purity == Purity::TotalPure` とならず純粋 DCE が停止する。
また、`propagate_interprocedural_purity`（`mcore.rs:915-966`）がこの `MutOrHostEffect` を呼び出し元関数へ伝播するため、`inline_small_funcs` の展開条件（`f.purity <= Purity::PartialPure`）が満たされなくなり、mSSA の `CoreExpr::App`（`mssa.rs:2704-2706`）では不要な例外検査 `emit_exc_unwind_check` が発行される。

### 4. `is_scrutinee_reused` の `field_from` 一律抑止

`lower_tail_expr`（`mssa.rs:1173`）および `lower_val_expr`（`mssa.rs:2846`）は、`Case` 分岐のすべての `LoadField` に対して `b.field_from.insert(f_reg, s_reg)` を記録する。
続く `is_scrutinee_reused`（`mssa.rs:1244-1262`）は、`field_from.contains_key(&s_reg) || field_from.contains_key(&orig_s_reg)` が真であれば無条件に `true` を返す（`1253-1255` 行目）。

この条件により、リストや木構造の走査のように親セルから取り出した子構築子に対して `Case` マッチし、同サイズの新しい構築子を返す再帰関数では、`DropReuse` が一切生成されない。
これが `micro` の `reuse_allocs = 0` および `peghs_direct` 最適化時の `reuse_allocs = 42` という極端な低水準の直接原因である。

## 実装すること

### 1. 所有権、借用、一意性、および再利用解析の単一パイプライン化

`crates/mimoid-ir/src/mssa.rs` のパス順序を再編し、`insert_shared_dups` と `propagate_owned_params` を単一の型認識所有権、借用、および一意性解析パスへ統合する（`ADR 0149` の HLIR/LLIR 分割がある場合は HLIR 後半から LLIR 前半の同一順序に配置する）。

1. 型推論の先行実行: `infer_vreg_types`（および閉じた構築子フィールド解析）を所有権解析と再利用解析の前に実行し、各 `VReg` が RC 管理対象（`HeapPtr`、`Bytes`、`HostOpaque`、`Unknown`）かスカラーかを確定する。
2. 単一の所有権および借用不動点（`analyze_ownership_and_borrowing`）: 現在の `insert_shared_dups`（`mssa.rs:2268-2409`）、`is_vreg_reused` による初期 `borrowed_params` 決定（`805-810` 行目）、`propagate_owned_params`（`8954-9075` 行目）、および `TailCall` 借用解除ループ（`9132-9191` 行目）を廃止し、単一のプログラム全体不動点に統合する。
3. 借用契約の規則: `is_pub`（`main` を除く）かつ間接呼び出し標的（`MakeClosure`、`MakeBounceClosure`）の関数パラメータ、ならびにエスケープ位置（`AllocCon` / `AllocReuse` / `MakeClosure` / `MakeBounceClosure` / `StoreField` / `AllocThunk` / `ExcThrow` / `Return`、非借用 callee 引数、または展開されない `TailCall` の所有引数）へ流れるパラメータと、`DropReuse` 対象となるパラメータを所有（非借用）とし、それ以外を `borrowed_params` に認定する。
4. SSA レベルの再利用計画と一意性検証（`plan_reuse_and_uniqueness`）: `lower_func` 内の早期 `maybe_emit_reuse` 依存を段階的に SSA パスへ移すか、統合した `borrowed_params` と `BitSet` 生存情報に基づいて `DropReuse` / `AllocReuse` の成立条件を検証する。
   その際、早期 `Dup` 挿入（旧 `insert_shared_dups`）が存在しない状態で前方一意性解析を走らせ、`guaranteed_unique` 判定を行う。
5. 単一の `insert_perceus_rc` による RC 確定: 確定した `borrowed_params`、生存集合（`BitSet` ベース）、および `DropReuse` / `AllocReuse` 計画に従い、`Dup`、`Drop`、および未使用フィールドの `Drop` を一度だけ挿入する。
   `TailCall` および `CondBr` / `Br` エッジ上の `Dup` / `Drop` も同パスで一貫して扱う。

### 2. 共有健全性の確立と `_hcon` / `wrapped_con` の撤廃

上記の単一所有権および再利用パスによって、以下の共有健全性規則を mSSA 上で保証する。

1. `DropReuse` の所有前提: `DropReuse { src, .. }` は `src` が非借用（所有）であり、かつ `DropReuse` 地点以降で `src` および `src` の `Copy` / ブロック引数エイリアスが一切生存しない（`!live_after`）場合にのみ維持する。
   `src` が借用パラメータまたは後続生存値である場合は、`DropReuse` を無効化して通常の `AllocCon` へ戻すか、所有参照を分離する。
2. `LoadField` の所有権転送とフォールバック規則: セル `p` が同一経路上で消費されて `DropReuse` される場合、`p` の RC 管理フィールド `f` は最大 1 回の移動（move）のみを追加 `Dup` なしで受け継ぐ。
   複数回使用されるフィールド、あるいは `p` が `rc > 1` だった場合のフォールバック分岐（`dup_bb`）では、`Dup { src: f }` を必ず発行する。
3. 未消費フィールドの解放保証: `DropReuse` により `rc == 1` のセル `p` が再利用されるとき、`AllocReuse` がペイロードを上書きする前に、`p` が保持していた RC 管理フィールドのうち消費されない（または移動されない）すべてのフィールドに対して `Drop` を発行する。
4. `_hcon` の撤廃: `languages/haskell/src/lower.rs:883-918,939` から `CON_TMP`（`"_hcon"`）、`con` 内の `LetRec` ラッパー、`wrapped_con`、および `force` / `is_atomic` の `wrapped_con` 分岐を削除し、`con` は直接 `make_con(tag, name, fields)`（`CoreExpr::MakeCon`）を返す。

### 3. `let_strict` の `MutOrHostEffect` 汚染除去と `delay_strict` 改善

`languages/haskell/src/lower.rs:3780-3787` の `let_strict` と `crates/mimoid-ir/src/mcore.rs:9444-9451` の純度扱いを次のように改める。

1. `let_strict` の純度変更: `let_strict` が発行する `CoreExpr::Let` の `purity` を `Some(Purity::MutOrHostEffect)` から変更する。
   具体的には、値が既に WHNF であるか本体で必ず評価される場合は `purity: None` とし、未使用になり得る正格パターン（`!x` や `seq`）で未評価サンクの強制評価（発散や例外の保持）を残す必要がある場合のみ `Some(Purity::PartialPure)` を指定する。
2. `mcore.rs` の純度保持修正: `simplify_core`（`mcore.rs:9444-9451`）において、`purity >= Purity::PartialPure`（`PartialPure`、`ReadOnlyEffect`、`MutOrHostEffect`）の場合は `purity.max(inferred_p)` を下限として維持し、`PartialPure` のまま純粋 DCE（`eff_purity == Purity::TotalPure`）から保護する。
   同時に、`MutOrHostEffect` への不当な昇格を行わないため、`inline_small_funcs`（`<= Purity::PartialPure`）と例外解析（`ADR 0147`）が阻害されない。
3. `delay_strict` の既知 WHNF 判定: `languages/haskell/src/lower.rs` のローワリング状態に既知 WHNF 変数集合（`whnf_vars`）を追加し、非ボックス化型、リテラル、既強制変数、および正格構築子フィールド由来の `E::Var(_)` を `delay_strict`（`1765-1778` 行目）へ渡したときは冗長な `Force(Var)` と `let_strict` を生成せず `e` をそのまま返す。

### 4. `is_scrutinee_reused` の `field_from` 一律抑止の安全な解除

`crates/mimoid-ir/src/mssa.rs:1244-1262` の `is_scrutinee_reused` から `if field_from.contains_key(&s_reg) || field_from.contains_key(&orig_s_reg) { return true; }`（`1253-1255` 行目）を削除する。

代わりに、`LoadField` 由来の `s_reg`（親セル `parent` から取り出された子セル）の再利用安全性を次の規則で保証する。

1. 親セルが借用パラメータであるか `DropReuse` / 消費後に依然として生存している場合、`LoadField` 後の `s_reg` は親から独立した所有参照を持たないため、`insert_perceus_rc` が `LoadField` 後に `Dup { src: s_reg }` を挿入する（あるいは `Dup` を行えない場合は `DropReuse` 対象から外す）。
   このとき `s_reg` は `guaranteed_unique: false` として実行時の `rc == 1` 検査に委ねる。
2. 親セル `parent` が一意所有かつ `DropReuse` または消費によって死ぬ場合、`LoadField` が `s_reg` の所有権を `parent` のスロットからそのまま移動し、`parent` 側での再参照を防ぐ。
   さらに `s_reg` が `DropReuse` 地点以降で死んでいれば、`DropReuse(s_reg)` が実行時 `rc == 1` の子セルを安全に再利用できる（子が他所と共有されている場合は `rc > 1` となり、実行時 `DropReuse` が `0` を返して通常の解放と新規確保へフォールバックする）。
3. `AllocReuse` の `guaranteed_unique: true` 化（無分岐再利用）は、親セルからの所有権移動と子セル自身の一意性の双方が前方データフローで証明された場合にのみ許可し、それ以外は `guaranteed_unique: false` を維持する。

## 実装しないこと

- 参照カウント方式からトレース型ガベージコレクションへの移行は行わない。
- [ADR 0149](0149-split-mssa-into-hlir-llir-and-tagged-immediates.md) で扱う HLIR と LLIR の構造分割やタグ付き即値の導入自体は本 ADR では行わない（ただし本 ADR のパス順序は同分割と整合する）。
- [ADR 0145](0145-single-cell-thunk-direct-call-and-escape-adapters.md) で扱う単一セルサンク表現や `result_traced` 修正は本 ADR の範囲外とする。
- `simplify_core` における一般の再帰的 `LetRec` インライン展開は本 ADR の範囲外とする（`_hcon` 自体を生成しないことで解決する）。

## 型とデータ構造

`crates/mimoid-ir/src/mssa.rs` の所有権および再利用解析が単一パスとして共有する関数要約と再利用メタデータを次のように定義する。

```rust
/// 統合所有権および借用解析が計算する関数単位の所有権要約
pub struct OwnershipSummary {
    /// 呼び出し元が所有権を手放さずに渡せる引数位置
    pub borrowed_params: BTreeSet<usize>,
    /// 呼び出し時点で RC == 1（一意所有）が保証される引数位置
    pub unique_params: BTreeSet<usize>,
    /// 呼び出し後に未展開 TailCall 等で消費される引数位置
    pub consumed_params: BTreeSet<usize>,
}

/// DropReuse の安全性検証に必要なメタデータ
pub struct ReuseSiteInfo {
    pub drop_reuse_bb: BlockId,
    pub drop_reuse_inst: usize,
    pub scrut_reg: VReg,
    /// field_from 由来の場合は親セルの VReg
    pub parent_scrut: Option<VReg>,
    /// LoadField から移動されるフィールドのうち、rc > 1 フォールバック時に Dup が必要な VReg
    pub fallback_dup_fields: Vec<VReg>,
    /// rc == 1 再利用時に AllocReuse 前で解放すべき未使用 RC 管理フィールド
    pub unused_rc_fields: Vec<VReg>,
    /// 前方一意性解析により rc == 1 が静的に保証されたか
    pub guaranteed_unique: bool,
}
```

`languages/haskell/src/lower.rs` のローワリング状態（`LowerState` 相当）には、既知の WHNF 変数を追跡する `whnf_vars: BTreeSet<String>` を追加し、`CON_TMP` と `wrapped_con` を削除する。

## 不変条件

- `I1`: プログラム内のいずれの関数呼び出し、クロージャ捕捉、または構築子再利用経路においても、RC 管理オブジェクトに対する Use-After-Free（解放済みまたは上書き済みセルへの読み書き）が発生しない。
- `I2`: 同一の所有参照に対して `Drop` または `rc == 1` の `DropReuse` が複数回実行される二重解放（Double-Free）が発生しない。
- `I3`: `rc > 1`（共有状態）のセルに対して `AllocReuse { guaranteed_unique: true }` による無条件のインプレース上書きが行われず、`DropReuse` 経路では共有元が引き続き有効な値を保持する。
- `I4`: `DropReuse` で `rc == 1` のセルを再利用するとき、旧セルの消費されない RC 管理フィールドはリークせず `Drop` され、フォールバック時（`rc > 1`）に生き残るフィールドは正しく `Dup` される。
- `I5`: Haskell フロントエンドが生成する任意の構築子式（`fields` 非空を含む）の mCore 表現に `_hcon` 名の `LetRec` ラッパーが含まれない。
- `I6`: 純粋な式を束縛する `let_strict`（バンパターンを含む）によって、外側の関数の `CoreFunc.purity` が `Purity::MutOrHostEffect` に引き上げられず、かつ副作用、発散、または例外の可能性を持つ未使用バンパターンの正格評価が誤って削除されない。
- `I7`: `LoadField` で取り出した子構築子を再利用するプログラム（例: リストや二分木のノード書き換え）において、`is_scrutinee_reused` による一律抑止を受けずに `DropReuse` / `AllocReuse` が生成され、共有入力と一意入力の双方で正しく動作する。

| 入力 | 期待 | 不変条件 |
| --- | --- | --- |
| 共有されたリスト `xs` に対して `map` と再参照を両方実行 | `DropReuse` が `rc > 1` を検知して元リスト `xs` を破壊せず正しい結果を返す | I1, I2, I3 |
| 一意所有の二分木 `Node l v r` の左部分木を書き換える再帰関数 | 親と子 `l` の双方で `DropReuse` が有効化されリークなく終了する | I1, I2, I4, I7 |
| 第 1 フィールド（RC 管理ヒープ値）を破棄し第 2 フィールドだけを残して同アリティ構築子を再利用 | `rc == 1` 再利用時に第 1 フィールドが `Drop` されリークしない | I2, I4 |
| `TailCall` と `CondBr` を含む関数で借用パラメータと所有パラメータを混在させて呼び出す | 統合解析により重複 `Dup` や解放漏れがなく RC 不均衡を起こさない | I1, I2 |
| Haskell ソースの `Just (1 + 2)` およびレコード構築子 | 生成 mCore に `_hcon` `LetRec` が現れず直接 `MakeCon` になる | I5 |
| 純粋式 `let !x = y + 1 in 42` と発散式 `let !x = error "boom" in 42` | 前者は `MutOrHostEffect` にならず DCE 可能であり後者は `PartialPure` として保持され `error "boom"` を起こす | I6 |
| `delay_strict` へ既知 WHNF 変数（`Int#` や既強制束縛）を渡す式 | 冗長な `Force(Var)` と `MutOrHostEffect` 束縛を生成しない | I6 |
| 空モジュール（構築子も関数もなし） | 所有権解析および再利用解析がパニックせず空プログラムを返す | I1, I2, I5 |

## 受けいれ条件

- `A1`: `crates/mimoid-ir/src/mssa.rs` から `insert_shared_dups` と別個の `propagate_owned_params` 不動点が廃止され、型推論後の単一所有権、借用、一意性、および再利用パイプラインへ置き換わっている。
- `A2`: `languages/haskell/src/lower.rs` から `CON_TMP`（`"_hcon"`）および `wrapped_con` が削除され、ビルド後テストの IR ダンプで `_hcon` 出現数が `0` になる。
- `A3`: `languages/haskell/src/lower.rs` の `let_strict` が `Purity::MutOrHostEffect` を無条件に付与しなくなり、`crates/mimoid-ir/src/mcore.rs` の純粋 DCE と `inline_small_funcs` が阻害されない。
- `A4`: `is_scrutinee_reused` の無条件な `field_from` 抑止が解除され、`I1` から `I7` を検証する自動テスト（`adr0146_i*`）および既存全テストが通過する。
- `A5`: `micro.hs` および `tett23/peg-hs`（`PegHsEntryDirect.hs`）のコンパイルと実行において、`reuse_allocs` の増加、`_hcon = 0`、および `__mimoid_dup` / `__mimoid_drop` / `__mimoid_alloc_uninit` / `_mimoid_free_cell` の合計実行時コストの減少を計測し、`docs/benchmarks/` に記録する（具体的な削減幅は実装後に実測する）。

## テスト設計

テスト名は `dotfiles ADR 0124` に従って `adr0146_i<番号>_...` および `adr0146_a<番号>_...` を付与し、`crates/mimoid-ir/tests/adr0146.rs` および `languages/haskell/tests/adr0146.rs` に配置する。

1. `adr0146_i1_i2_i3_shared_vs_unique_reuse_soundness`: 共有構築子と一意構築子の双方で `DropReuse` / `AllocReuse` を実行し、元値の破壊、UAF、二重解放、およびメモリリーク（`__mimoid_heap_in_use()` の残存）がないことを検証する。
2. `adr0146_i3_branchless_reuse_requires_static_uniqueness`: 複数経路から共有され得る `VReg` に対して `AllocReuse { guaranteed_unique: true }` が生成されないことを SSA IR 検査で確認する。
3. `adr0146_i4_unused_rc_field_dropped_on_reuse`: 未使用のヒープ参照フィールドを持つ構築子を再利用したとき、旧フィールドに `Drop` が発行されヒープ使用量が増えないことを検証する。
4. `adr0146_i1_i2_tailcall_ownership_transfer_soundness`: `TailCall` と `CondBr` を含む相互再帰関数で借用パラメータと所有パラメータの受け渡しを行い、クラッシュやリークが起きないことを検証する。
5. `adr0146_i5_haskell_con_emits_direct_makecon_without_hcon`: Haskell の非空構築子とレコード式をローワリングした mCore IR に `_hcon` および対応する `LetRec` が存在せず、直接 `MakeCon` が出力されることを検証する。
6. `adr0146_i6_let_strict_preserves_purity_and_bang_semantics`: 純粋な `let !x = a + b in c` を含む関数の `CoreFunc.purity` が `MutOrHostEffect` にならず最適化で除去または展開される一方、`let !x = error "boom" in 42` は評価時に `"boom"` を発生させることを検証する。
7. `adr0146_i7_field_from_scrutinee_enables_reuse`: リスト反転または二分木ノード更新の `Case` において `LoadField` 由来の `scrutinee` に `DropReuse` / `AllocReuse` が生成され、共有入力でも誤動作しないことを検証する。
8. 手動およびベンチマーク確認（`A5`）: `micro.hs` と `PegHsEntryDirect.hs` に対して `reuse_allocs`、`Dup`/`Drop` 数、および `/usr/bin/sample` のランタイム比率を計測して `docs/benchmarks/` に保存する。

## トレードオフ

### 利点

- 所有権、借用、一意性、および再利用の解析を型推論後の単一パイプラインに統合することで、二重の不動点と三重の `BTreeSet` 生存計算を排除し、静的保証の整合性を保てる。
- `_hcon`（`26,116` 箇所）の撤廃により、`simplify_core` での `Case`-of-known-`MakeCon` 畳み込みと `contains_matching_alloc` が回復する。
- `field_from` の一律抑止解除により、再帰的データ構造の走査でインプレース再利用が機能し、確保と解放の負荷が大幅に削減されると見込まれる（削減幅は未実装のため `A5` で実測する）。

### リスクと緩和策

- 共有健全性の検証に抜けがあると、`DropReuse` による UAF や二重解放という致命的なメモリ破壊を引き起こす。
  そのため、`guaranteed_unique: true` の適用を前方一意性証明が成立した箇所に厳格に限定し、疑わしい経路は `guaranteed_unique: false`（実行時 `rc == 1` 検査）へ倒す設計とし、ヒープ残存検査付きの共有および一意の境界テスト（`I1` から `I4`）を必須とする。
- `let_strict` から `MutOrHostEffect` を外すと、未使用の正格束縛（`let !x = error "boom" in 42`）が純粋 DCE で消える危険がある。
  このリスクは、`mcore.rs:9445` で明示的 `Purity::PartialPure` を `TotalPure` へ格下げしない規則を導入し、強制が必要なバン束縛に `PartialPure` を維持することで防ぐ。

## 参考文献

- `docs/research/2026-12-19-ir-architecture-and-hotspot-audit.md`（2026-12-19 監査報告）
- `crates/mimoid-ir/src/mssa.rs`（`51-64`, `609-629`, `805-810`, `1173-1190`, `1244-1262`, `2216-2428`, `2669-2682`, `2846-2863`, `8186-8235`, `8544-9620` 行）
- `languages/haskell/src/lower.rs`（`883-941`, `1039-1060`, `1765-1778`, `3780-3787` 行）
- `crates/mimoid-ir/src/mcore.rs`（`10-15`, `767-966`, `9444-9502` 行）
- `crates/mimoid-native/src/aarch64.rs`（`5997-6040` 行）
- [ADR 0092](0092-mssa-perceus-uniqueness-and-local-alloc.md)
- [ADR 0104](0104-general-perceus-rc-and-closure-drop.md)
- [ADR 0124](0124-haskell-inline-pragma-and-strict-let.md)
- [ADR 0127](0127-perceus-rc-borrowing-and-freelist-optimization.md)
- [ADR 0143](0143-fix-strict-record-fields-and-dotted-ctor-lookup.md)
- `dotfiles ADR 0124`（不変条件、受けいれ条件、およびテスト名の規則）
