# LLVM の実装から選ぶ mSSA の最適化候補

## 概要

LLVM の最適化パスのうち、mimoid の mSSA を減らせるものと、コンパイル時間を抑えながら適用できるものを調べた。
優先候補は、分岐辺ごとの定数伝播と、支配木を使った共通部分式除去である。
現行 mimoid で、両方の流入辺が同じ定数を渡すのに比較と到達不能なホスト呼び出しが残る例と、支配元で計算済みの加算が 2 回残る例を再現した。
どちらも LLVM 21.1.8 の対応するパスで削減できた。
固定幅整数の小さな簡約にも余地があり、`x xor x` が現行 mSSA に残ることを確認した。

既存の `workloads.json`、`cyclic_ones.json`、`choose.json` のダンプには、定数を直接参照する条件分岐や、今回の条件で検出できる支配下の同形二項演算は現れなかった。
合成例で成立する変換が実ワークロードでどの程度発生するかと、コンパイル時間・実行時間の改善量は未計測である。

## 範囲と方法

mimoid は `933e224e2b86dfc22c317fc851aeee966d888d0c` を対象にした。
LLVM の公式リポジトリは `ghq list -p` で既存の clone を探し、`ghq get --shallow` で取得した。
手元の `opt` と版をそろえるため、別にタグ `llvmorg-21.1.8` を shallow sparse clone した。
LLVM の中間表現のパスと upstream テストはタグの `2078da43e25a4623cab2d0d60decddf709aaea28` を読んだ。
Wasm の構造化を補足した箇所は既定ブランチの shallow clone の `1814a261a1efa3d8bc0105408dd5c13618c6bd9f` を読んだ。

検索には `LLVM SimplifyCFG hoist sink common instructions`、`LLVM SCCP SCCPSolver executable edges`、`LLVM EarlyCSE dominance`、`LLVM ADCE JumpThreading`、`Wegman Zadeck Constant Propagation with Conditional Branches` を使った。
LLVM の公式パス一覧、論文、clone した実装とテストを照合し、個別のパスを `opt -verify-each` で動かした。
mimoid は Apple Silicon の macOS 27.0 でビルドし、標準最適化の mSSA と `optimize: false` の実行結果を確認した。
実行には Node.js 26.13.1 を使った。
LLVM を mimoid のバックエンドとして組み込む検討は範囲外とした。

## 現行パイプラインと候補

mSSA の関数内パスは、条件分岐の if-conversion、ループ不変式移動（LICM）、共通部分式除去（CSE）、再結合、2 回目の CSE、未使用の命令とブロック引数の掃除の順に動く。
その後のコンパイル経路では、トランポリン降下と ABI・Wasm インポート収集を経て、燃料計量なしの通常最適化時に [ADR 0034](../adr/0034-mssa-cfg-compaction.md) の CFG 圧縮を行う。
CFG 圧縮が扱うのは、入口から構造的に辿れないブロック、引数を同順序でそのまま渡す中継ブロック、前向きの単一流入辺で連結できるブロックである。
[P1] [P2]

| 優先度 | LLVM の技法 | mimoid で確認した余地 | 最初に扱う形と制約 |
| --- | --- | --- | --- |
| 1 | `SCCP` と `SimplifyCFG` | CSE は定数の演算や `Select` を畳むが、流入辺を使ってブロック引数を定数と証明したり、その結果で `CondBr` を置き換えたりしない | `ConstInt`、`ConstBool`、型と意味が確定した演算から始め、到達可能な辺で定数が一致する引数だけを定数化する。既存の CFG 圧縮と DCE で掃除する。[P1] [P3] [P4] |
| 1 | `EarlyCSE` の支配木とスコープ付き表 | 現行 CSE は入口ブロックの式表と定数ベクタを残りのブロックごとに複製する。非入口ブロックの式は、そのブロックが支配する先でも再利用しない | 同じ定義が全経路で先に実行される固定幅スカラー演算に絞る。支配木を作る時間、表の複製を減らせる量、レジスタ生存範囲が延びる影響を合わせて比較する。[P1] [P5] |
| 2 | `InstCombine` の小さな正規化 | 固定幅スカラーの `x xor x` が、現行の定数畳み込みと再結合の後にも残る | `xor x,x → 0` のように、型と演算の意味が明確な規則を既存の簡約へ足す。LLVM の `poison`、シフト、オーバーフローの前提は規則ごとに確認する。[P1] [P6] |
| 2 | `SimplifyCFG` の空ブロック転送と共通末尾の移動 | 転送時の引数の並べ替え、同じ宛先かつ同じ引数列の条件分岐、分岐の両腕に残る共通末尾に余地がある | まず同じ宛先・同じ引数列を 1 辺にする。次に転送先の引数列を合成できる空ブロックを扱う。共通末尾は支配と用途を検証し、固定幅スカラー演算 1 個程度から試す。[P2] [P7] |
| 3 | `JumpThreading`、`ADCE` | LLVM は一部の流入辺だけで条件が確定する分岐や、到達可能でも結果に影響しない制御を簡約する | 命令複製なしの経路短絡と、実行済みの式を消せる局所形を先に探す。一般化にはコードサイズの上限、制御依存、停止性の検証が要る。[P8] |
| 別系統 | `MachineBlockPlacement`、Wasm の CFG 構造化 | AArch64 は後続ブロックへのジャンプを省ける。Wasm の複数ブロック関数は `pc` を設定し直して `br_table` のディスパッチへ戻る | ネイティブの配置は fall-through とスピルを同時に測る。Wasm では単純なダイヤ形・単一ループを直接出力する候補を検討する。どちらも mSSA の命令削減とは別の評価が要る。[P9] [P10] |

### SCCP と分岐辺

疎な条件付き定数伝播（SCCP）は、値の定数性と分岐辺の実行可能性を同時に調べる。
LLVM の `getFeasibleSuccessors` は定数の条件で選ばれる辺だけを登録する。
新しい流入辺を発見したときは合流先の `phi` を再評価し、`phi` は実行可能と判定済みの流入値だけから定数性を求める。
LLVM 21.1.8 は整数の定数範囲や `undef` も扱う。
mimoid の初期案では `未到達`、`定数`、`定数と確定できない` の状態で足りる。
関数の入力や追跡対象外の演算は定数と確定できない値として扱う。
[P3] [P4]

mSSA の条件分岐は、同じ相手に異なる引数列を持つ 2 本の辺を送れる。
LLVM のソルバーが使う「分岐元、分岐先」の組をそのまま使うと、mSSA の 2 本の引数列が区別できない。
mSSA の辺は分岐元と終端内の辺の位置で識別し、同じ宛先でも真側と偽側の引数を別個に追跡する必要がある。
条件が未知なら、`p(1)` と `p(2)` へ分かれる 2 辺を持つブロック引数 `p` は定数と確定できない。
また、ループの戻り辺が後から到達可能になれば、入口辺だけで得た定数が失われるので、書き換えは収束後に行う。
[P2] [P3]

### 支配木と CSE

支配木では、あるブロックに到達する全経路が通るブロックを支配元として参照できる。
LLVM の `EarlyCSE::run` は支配木を辿り、ブロックに入ると値表のスコープを積み、兄弟へ移る前に戻す。
mimoid でこの構造を使うと、入口以外の支配元にある式を再利用しつつ、兄弟分岐間で値を混ぜずに済む。
現行コードの `cse_ssa_impl` は入口の表と定数ベクタを非入口ブロックごとに clone するため、支配木の構築費用と、既存の複製費用の両方を測る価値がある。
[P1] [P5]

最初の対象は、同一オペランドと確定した型を持つ全域な固定幅スカラー演算とする。
同じ計算を再利用すると、支配元の値を下流まで保持することでレジスタ圧が増える場合がある。
現行 CSE の純粋呼び出し処理はブロック内で `Dup` を追加するため、呼び出しや所有権をまたぐ値への拡張には別の検証が要る。
ロードや `Force` にはメモリ状態やサンクの状態が関係するので、LLVM EarlyCSE の MemorySSA を使う部分も初期対象から外す。
[P1] [P5]

### 適用順と意味の保存

分岐の書き換えを試す位置は、トランポリン降下と ABI・Wasm インポート収集の後、既存 CFG 圧縮の直前が候補になる。
死んだ辺が分かると、既存の到達不能ブロック削除が有効になる。
その結果使われなくなった比較やブロック引数は後続の DCE で除ける。
初回は `--no-opt`、`Aggregated`、`Exact` で全変換を無効にする。
Wasm とネイティブは戻り辺の判定にブロック番号を使い、ネイティブの Exact ではブロックの命令数も燃料コストに入るためである。
[P1] [P2] [P9]

DCE 自体にもコンパイル時間を改善する候補がある。
現行の `dce_ssa` は使われていない命令を削除するたびに関数の用途数を数え直す。
副作用を持たない命令の用途数が 0 になったときにその定義を作業リストへ追加すれば、長い死んだ依存チェーンの反復走査を減らせる可能性がある。
まず現行 DCE と同じ削除判定・項目に限定し、削除集合と長いチェーンでの走査回数を比較する形で評価できる。
到達可能な分岐そのものの削除を伴う ADCE では、戻り値と副作用に加え、回り続けるループや例外への制御依存も扱わなければならない。
LLVM の実装も既定ではループ除去を有効にしていない。
[P1] [P8]

## 観察結果

| 合成入力 | 現行 mimoid の標準最適化で残るもの | LLVM 21.1.8 の個別確認 | mimoid の実行オラクル |
| --- | --- | --- | --- |
| `join_const` | 6 ブロック。2 本の辺から `40` を受ける `bb1` の比較・条件分岐と、到達しない `mark(9)` が残る | 同形の LLVM IR に `sccp,simplifycfg` を実行し、4 ブロック。2 本の入力依存なホスト呼び出しは残り、合流後は `ret i64 42` | 入力 `0` と `5` はともに `42`。呼び出し列はそれぞれ `[1]` と `[2]` |
| `dom_duplicate` | 同じ `x+y` が 4 箇所。非入口 `bb1` の加算は `bb3` と `bb4` を支配し、`bb2` を支配しない | LLVM の類似 CFG で `early-cse` が支配下の重複加算を再利用し、兄弟側の加算を保持 | 入力 `(0,0)`、`(0,4)`、`(3,4)` は `0`、`4`、`7`。呼び出し列は `[0]`、`[4,7]`、`[]` |
| `identity` | 1 ブロック、`BitXor` と `Return` | `instcombine` の後は `ret i64 0` | `i64::MIN` と `i64::MAX` ともに `0` |

現行 mimoid の標準最適化と最適化なしで、表の 7 入力の戻り値とホスト呼び出し列はすべて一致した。
標準最適化の Wasm を LLVM 21.1.8 の `llvm-objdump -d` で逆アセンブルすると、`join_const` と `dom_duplicate` はそれぞれ 6 と 5 の通常エントリを持つ `br_table` を含み、1 ブロックの `identity` は `br_table` を含まなかった。
LLVM 側は独立に書いた同形または類似の LLVM IR の構造検査であり、mimoid は今回候補のパスを追加していない。
LLVM の追加試行では、`simplifycfg<sink-common-insts>` で共通末尾のケースが 1 ブロックになり、`adce,simplifycfg` で結果に不要な分岐が 1 個の `ret` に縮んだ。
`jump-threading` は流入辺の片側で定数と分かる比較を省き、動的な辺の比較を残した。
上流テストは SCCP 系 2 件、EarlyCSE 1 件、SimplifyCFG 1 件、JumpThreading 2 件、InstCombine 1 件を FileCheck で通し、ADCE の無限ループを含む 1 件を検証器で通した。

| 既存入力 | 関数 | 基本ブロック | `CondBr` | `Br` | 命令と終端の合計 |
| --- | ---: | ---: | ---: | ---: | ---: |
| `benchmarks/workloads.json` | 47 | 151 | 39 | 58 | 462 |
| `benchmarks/cyclic_ones.json` | 2 | 9 | 3 | 2 | 26 |
| `benchmarks/mssa-cfg/choose.json` | 1 | 1 | 0 | 0 | 7 |

既存 3 入力では、`ConstInt` または `ConstBool` を直接参照する条件分岐、同じ宛先を持つ条件分岐、非入口の別ブロックで支配される完全同形の `BinOp` は各 0 件だった。
この走査で扱ったのはダンプ上の条件と仮想レジスタ番号の完全一致である。
ブロック引数越しの値の一致、同値な式や可換演算、分岐条件から得られる制約は集計に入れていない。

## 再現と残る問い

通常の mSSA ダンプは、mimoid のリポジトリルートから次のコマンドで取得する。
`--dump-mssa` の出力先は標準エラーである。
構造検査では `ssa fn` と `bbN` の行、および 4 文字のインデントで始まる命令と終端の行を数えた。

```sh
cargo build --locked
dir=$(mktemp -d)
for name in workloads cyclic_ones mssa-cfg/choose; do
    target/debug/mimoid compile "benchmarks/$name.json" \
        --target wasm32-unknown-unknown --dump-mssa \
        -o "$dir/${name##*/}.wasm" 2>"$dir/${name##*/}.mssa"
done
```

LLVM のテストはタグ `llvmorg-21.1.8` のルートで実行する。
`opt` と `FileCheck` には LLVM 21.1.8 を使う。
以下の 2 コマンドは、条件が既知の支配下と未知の合流先を区別する EarlyCSE、および複数の流入辺がある SCCP 系の回帰例を再現する。
後者は手続き間 SCCP の upstream テストであり、関数内 `sccp` の同形入力は後掲の LLVM IR で確認できる。

```sh
file=llvm/test/Transforms/EarlyCSE/conditional.ll
opt -verify-each -passes=early-cse -earlycse-debug-hash -S "$file" | FileCheck "$file"
file=llvm/test/Transforms/SCCP/switch.ll
opt -verify-each -passes=ipsccp -S "$file" | FileCheck "$file"
```

性能評価では、同じ release ビルド条件でパスの有無だけを変え、合成入力、既存 3 入力、パターンマッチや分岐の多い実入力を揃える。
IR のブロック・命令数だけでなく、Wasm 関数本体とネイティブのコードサイズ、ネイティブのスピル数、パス時間、コード生成時間、実行時間を記録する。
正当性の比較には戻り値、トラップと終了状態、ホスト呼び出し、参照カウントの操作順、ABI とインポート順を使う。
追加する回帰入力には、同じ宛先への異なる引数、ループの戻り辺、停止しないループ、所有権を持つ値、計量ありと最適化なしを含める。
[既存の CFG 圧縮の計測手順](mssa-cfg-compaction.md#実装前後の計測を再現する)を流用できる。

## 参考文献

- [P1] mimoid、`933e224` の [関数内パス](../../src/mssa.rs#L432)、[CSE](../../src/mssa.rs#L2808)、[DCE](../../src/mssa.rs#L3229)、[バックエンドへの入力準備](../../src/lib.rs#L786)。
- [P2] mimoid、`933e224` の [ADR 0034](../adr/0034-mssa-cfg-compaction.md)、[CFG 圧縮](../../src/mssa/cfg.rs#L21)、[既存ダンプと計測](../benchmarks/2026-12-13-mssa-cfg-compaction.md)。
- [P3] LLVM、`llvmorg-21.1.8` の [SCCP の実行と書き換え](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Scalar/SCCP.cpp#L54-L116)、[実行可能な辺と phi の評価](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Utils/SCCPSolver.cpp#L1145-L1331)、[switch の回帰テスト](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/test/Transforms/SCCP/switch.ll)。
- [P4] Mark N. Wegman、F. Kenneth Zadeck、[Constant Propagation with Conditional Branches](https://cs.brown.edu/research/pubs/techreports/reports/CS-91-22.html)、1991 年。SCC の節。
- [P5] LLVM、`llvmorg-21.1.8` の [値の検索と置換](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Scalar/EarlyCSE.cpp#L1532-L1562)、[支配木の走査](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Scalar/EarlyCSE.cpp#L1791-L1840)、[条件の回帰テスト](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/test/Transforms/EarlyCSE/conditional.ll)。
- [P6] LLVM、`llvmorg-21.1.8` の [InstCombine の契約](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/InstCombine/InstructionCombining.cpp#L6-L32)、[xor の回帰テスト](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/test/Transforms/InstCombine/xor.ll)、[LLVM Language Reference](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/docs/LangRef.rst)。
- [P7] LLVM、`llvmorg-21.1.8` の [空ブロックと phi の転送](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Utils/Local.cpp#L1149-L1221)、[共通末尾の移動](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Utils/SimplifyCFG.cpp#L2252-L2390)、[パスの順序](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Passes/PassBuilderPipelines.cpp#L735-L779)。
- [P8] LLVM、`llvmorg-21.1.8` の [ADCE の生存性](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Scalar/ADCE.cpp#L245-L281)、[JumpThreading の複製コスト](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/Transforms/Scalar/JumpThreading.cpp#L426-L489)、[公式パス一覧のソース](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/docs/Passes.rst)。
- [P9] mimoid、`933e224` の [Wasm のディスパッチ](../../src/wasm.rs#L4321)、[Wasm の燃料計量](../../src/wasm.rs#L5733)、[AArch64 の燃料計量](../../src/native/aarch64.rs#L4748)、[AArch64 の fall-through](../../src/native/aarch64.rs#L4863)、[x86_64 の燃料計量](../../src/native/x86_64.rs#L4649)。
- [P10] LLVM、`llvmorg-21.1.8` の [MachineBlockPlacement](https://github.com/llvm/llvm-project/blob/llvmorg-21.1.8/llvm/lib/CodeGen/MachineBlockPlacement.cpp#L249-L275)。`1814a26` の Wasm [CFG の順序決定](https://github.com/llvm/llvm-project/blob/1814a261a1efa3d8bc0105408dd5c13618c6bd9f/llvm/lib/Target/WebAssembly/WebAssemblyCFGSort.cpp#L178)、[ブロックとループの構造化](https://github.com/llvm/llvm-project/blob/1814a261a1efa3d8bc0105408dd5c13618c6bd9f/llvm/lib/Target/WebAssembly/WebAssemblyCFGStackify.cpp)、[非可約な制御フローの処理](https://github.com/llvm/llvm-project/blob/1814a261a1efa3d8bc0105408dd5c13618c6bd9f/llvm/lib/Target/WebAssembly/WebAssemblyFixIrreducibleControlFlow.cpp#L8-L33)。

ソース・資料を確認した日は 2026-12-13。
リリースサイトの HTML 版 `Passes.html` と `LangRef.html` は検索ツールから取得できなかったため、同じタグの公式リポジトリにある RST 原本を参照した。

## 付録 合成入力

次の Rust コードを `mssa_probe.rs` として保存し、mimoid のルートで `cargo build --locked` を実行する。
続けて `rustc --edition=2024 --extern mimoid=target/debug/libmimoid.rlib mssa_probe.rs -o mssa_probe` と `./mssa_probe` を実行する。
`mimoid-opt.mssa` と `mimoid-noopt.mssa` を比較できる。
生成した Wasm を Node.js で実行する場合は、インポート `probe.mark` へ引数を記録して `0n` を返す関数を渡す。

<details>
<summary>mimoid の Rust 入力</summary>

```rust
use mimoid::frontend_ir::{
    FrontendCoreModule, FrontendExpr as E, FrontendFunc, FrontendHostEffect,
    FrontendValType as T, MCORE_IR_SCHEMA_VERSION_V2, PrimOp, Purity,
};
use mimoid::{CompileOptions, compile_frontend_core};
fn v(name: &str) -> E { E::Var(name.into()) }
fn n(value: i64) -> E { E::IntLit(value) }
fn bin(op: PrimOp, left: E, right: E) -> E { E::Prim { op, args: vec![left, right] } }
fn branch(cond: E, yes: E, no: E) -> E {
    E::If { cond: Box::new(cond), then_br: Box::new(yes), else_br: Box::new(no) }
}
fn effect(arg: E, body: E) -> E {
    E::Let {
        name: "ignored".into(),
        value: Box::new(E::Perform { eff: None, op: "mark".into(), args: vec![arg] }),
        body: Box::new(body),
        purity: None,
    }
}
fn jump(value: E) -> E { E::Jump { name: "done".into(), args: vec![value] } }
fn function(name: &str, args: &[&str], body: E) -> FrontendFunc {
    FrontendFunc {
        name: name.into(), is_pub: true,
        params: args.iter().map(|arg| (*arg).into()).collect(),
        param_types: vec![T::Scalar; args.len()], ret_type: T::Scalar,
        constraints: vec![], erased_params: Default::default(), assumes: vec![], body,
    }
}
fn main() {
    let join = E::Join {
        name: "done".into(), params: vec!["p".into()],
        body: Box::new(branch(
            bin(PrimOp::Eq, v("p"), n(40)),
            bin(PrimOp::Add, v("p"), n(2)),
            effect(n(9), n(3)),
        )),
        cont: Box::new(branch(
            bin(PrimOp::Eq, v("x"), n(0)),
            effect(n(1), jump(n(40))), effect(n(2), jump(n(40))),
        )),
    };
    let duplicated_add = || bin(PrimOp::Add, v("x"), v("y"));
    let dom = branch(
        bin(PrimOp::Eq, v("x"), n(0)),
        effect(duplicated_add(), branch(
            bin(PrimOp::Eq, v("y"), n(0)),
            duplicated_add(), effect(n(7), duplicated_add()),
        )),
        duplicated_add(),
    );
    let module = FrontendCoreModule {
        schema_version: MCORE_IR_SCHEMA_VERSION_V2, source_lang: None,
        ctors: vec![], builtins: vec![],
        host_effects: vec![FrontendHostEffect {
            eff: None, op: "mark".into(), params: vec![T::Scalar], ret: T::Scalar,
            purity: Purity::MutOrHostEffect, import_module: Some("probe".into()),
            import_name: Some("mark".into()), metered: false,
        }],
        funcs: vec![
            function("join_const", &["x"], join),
            function("dom_duplicate", &["x", "y"], dom),
            function("identity", &["x"], bin(PrimOp::BitXor, v("x"), v("x"))),
        ],
    };
    for (name, optimize) in [("opt", true), ("noopt", false)] {
        let output = compile_frontend_core(&module, &CompileOptions {
            optimize, emit_ir_dumps: true, ..Default::default()
        }).unwrap();
        std::fs::write(format!("mimoid-{name}.wasm"), output.artifact).unwrap();
        std::fs::write(format!("mimoid-{name}.mssa"), output.mssa_ir).unwrap();
    }
}
```

</details>

次の LLVM IR を `probes.ll` として保存する。
例えば `opt -verify-each -passes='sccp,simplifycfg' -S probes.ll` で `join_const` を確認できる。
ほかの関数は `early-cse`、`simplifycfg<sink-common-insts>`、`adce,simplifycfg`、`jump-threading`、`instcombine` をそれぞれ指定する。

<details>
<summary>LLVM IR の入力</summary>

```llvm
declare void @effect(i64)

define i64 @sccp_join() {
entry:
  %eq = icmp eq i64 40, 40
  br i1 %eq, label %yes, label %no
yes:
  br label %join
no:
  call void @effect(i64 9)
  br label %join
join:
  %v = phi i64 [40, %yes], [9, %no]
  %r = add i64 %v, 2
  ret i64 %r
}

define i64 @dom_cse(i64 %x, i64 %y, i1 %c, i1 %d) {
entry:
  br i1 %c, label %outer, label %sibling
outer:
  %first = add i64 %x, %y
  call void @effect(i64 %first)
  br i1 %d, label %inner, label %done
inner:
  %again = add i64 %x, %y
  ret i64 %again
done:
  ret i64 %first
sibling:
  %other = add i64 %x, %y
  ret i64 %other
}

define i64 @common_tail(i1 %c, i64 %x, i64 %y, i64 %z) {
entry:
  br i1 %c, label %left, label %right
left:
  call void @effect(i64 %x)
  %a = add i64 %x, %z
  br label %join
right:
  call void @effect(i64 %y)
  %b = add i64 %y, %z
  br label %join
join:
  %r = phi i64 [%a, %left], [%b, %right]
  ret i64 %r
}

define i64 @dead_control(i1 %c, i64 %n) {
entry:
  br i1 %c, label %a, label %b
a:
  %x = add i64 %n, 3
  br label %join
b:
  %y = add i64 %n, 8
  br label %join
join:
  %unused = phi i64 [%x, %a], [%y, %b]
  ret i64 42
}

define i64 @thread(i1 %c, i64 %x) {
entry:
  br i1 %c, label %left, label %right
left:
  call void @effect(i64 1)
  br label %test
right:
  call void @effect(i64 2)
  br label %test
test:
  %v = phi i64 [1, %left], [%x, %right]
  %is_one = icmp eq i64 %v, 1
  br i1 %is_one, label %eq, label %ne
eq:
  ret i64 42
ne:
  ret i64 3
}

define i64 @join_const(i1 %c) {
entry:
  br i1 %c, label %left, label %right
left:
  call void @effect(i64 1)
  br label %join
right:
  call void @effect(i64 2)
  br label %join
join:
  %p = phi i64 [ 40, %left ], [ 40, %right ]
  %ok = icmp eq i64 %p, 40
  br i1 %ok, label %normal, label %dead
normal:
  %value = add i64 %p, 2
  ret i64 %value
dead:
  call void @effect(i64 9)
  ret i64 3
}

define i64 @identity(i64 %x) {
entry:
  %v = xor i64 %x, %x
  ret i64 %v
}
```

</details>
