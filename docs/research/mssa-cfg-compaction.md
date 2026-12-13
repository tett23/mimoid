# mSSA に残る到達不能ブロックと中継分岐

## 概要

mSSA の基本ブロックには、実行されない命令を含むものと、引数を次のブロックへ渡すだけのものが残る。
条件式の小さな再現例では、4 ブロックのうち 2 ブロックが到達不能だった。
既存の `workloads.json` では 155 ブロックがすべて到達可能だったが、1 引数をそのまま渡すだけの中継ブロックが 4 個あった。
実装後のサイズと時間は [mSSA の制御フロー圧縮の計測](../benchmarks/2026-12-13-mssa-cfg-compaction.md) に記録した。

## 範囲と方法

基準は mimoid のコミット `cd073b4b8f48a42381f396388c88395ead1e94ae` とする。
`if_convert_diamonds`、`compute_reachable_blocks`、`dce_ssa`、`target <= cur_bb` を `rg` で検索して、最適化からコード生成までの呼び出しと分岐の処理を読んだ。
次に、最適化ありの `--dump-mssa` から `Br` と `CondBr` の辺を抽出し、関数ごとに `bb0` から辿った。
ブロック数は `--profile-json` の `ssa_blocks` と照合した。

## 詳細

| 入力 | mSSA 命令と終端命令 | 到達不能ブロック | 引数をそのまま転送する 1 引数の空ブロック | Wasm 出力 |
| --- | ---: | ---: | ---: | ---: |
| `choose.json` | 8 + 4 | 2 / 4 | 0 | 2,281 B |
| `benchmarks/workloads.json` | 311 + 155 | 0 / 155 | 4 | 10,705 B |
| `benchmarks/cyclic_ones.json` | 17 + 9 | 0 / 9 | 0 | 3,057 B |

`choose(x) = x + (x == 0 なら 7、そうでなければ 9)` では、既存の条件分岐変換が `bb0` に両分岐の定数と `Select` を移し、`bb0` から `bb3` へ直接分岐させる。
その後も `bb1` と `bb2` の定数と `Br` がダンプに残る。
`bb3` の実行可能な流入辺は `bb0` からの 1 本である。
従って、到達不能な 2 ブロックを取り除くと、`bb0` と `bb3` の連結が候補になる。
整数の `choose(0)` と `choose(5)` は Wasm と AArch64 の両方でそれぞれ 7 と 14 を返した。 [P1] [P2]

`workloads.json` で見つかった中継ブロックは、いずれも複数の辺から値を受け取り、同じ値を `bb3` に渡す。
中継ブロックの命令列は空で、終端は無条件分岐である。
単一流入のブロック連結とは別に、この形の中継分岐を前後の辺へ畳み込めるかを確認する。 [P2]

| 関数 | 中継ブロック | 流入元 | 転送先 |
| --- | --- | --- | --- |
| `mk_tree__direct` | `bb6(v10)` | `bb4`、`bb5` | `bb3` |
| `inc_tree__direct` | `bb4(v8)` | `bb5`、`bb7`、`bb8` | `bb3` |
| `sum_tree__direct` | `bb4(v8)` | `bb5`、`bb7`、`bb8` | `bb3` |
| `non_tail_mix__direct` | `bb6(v9)` | `bb4`、`bb5` | `bb3` |

Wasm コード生成は基本ブロックが 1 個の関数を直列に出力し、複数ある関数には `br_table` を使うディスパッチを出力する。
そのため `choose` でブロック連結まで成立すれば、分岐に加えてディスパッチを省ける可能性がある。
一方、Wasm とネイティブの燃料計量には、分岐先と現在のブロック番号の大小関係を使う経路がある。
中継分岐の除去は実行時の燃料消費を変え得るため、計量を無効にした場合から検証する。 [P3] [P4]

Wasm のホストインポート収集は全ブロックを走査する。
コード削減前と同じインポート一覧を維持する方法として、ブロック配置の変換前にインポートを収集する。 [P3]

## 再現と残る問い

Darwin arm64（macOS 27.0）、rustc 1.100.0、Node.js 26.13.1 で確認した。
`choose.json` は次の AST 入力である。

```json
{"decls":[
  {"kind":"sig","pub":true,"name":"choose","constraints":[],"row":null,
   "ty":{"kind":"fun","from":{"kind":"con","name":"Int","args":[]},"row":null,
         "to":{"kind":"con","name":"Int","args":[]}}},
  {"kind":"eq","name":"choose","pats":[{"kind":"var","name":"x"}],"wheres":[],
   "rhs":{"kind":"plain","expr":{"kind":"bin","op":"+",
     "left":{"kind":"var","mod":null,"name":"x"},
     "right":{"kind":"ternary","cond":{"kind":"bin","op":"==",
       "left":{"kind":"var","mod":null,"name":"x"},"right":{"kind":"num","val":"0"}},
       "then":{"kind":"num","val":"7"},"else":{"kind":"num","val":"9"}}}}}
]}
```

```sh
cargo build --release --locked --offline
dir=$(mktemp -d)
for input in choose.json benchmarks/workloads.json benchmarks/cyclic_ones.json; do
    name=$(basename "$input" .json)
    target/release/mimoid compile "$input" -o "$dir/$name.wasm" \
        --target wasm32-unknown-unknown --dump-mssa --profile-json 2>"$dir/$name.log"
done
target/release/mimoid compile choose.json -o "$dir/choose.o" \
    --target aarch64-apple-darwin --emit obj --dump-mssa --profile-json 2>"$dir/choose-native.log"
node -e 'const fs=require("fs"); WebAssembly.instantiate(fs.readFileSync(process.argv[1])).then(({instance})=>console.log(instance.exports.choose(0n),instance.exports.choose(5n)))' "$dir/choose.wasm"
cat >"$dir/driver.c" <<'C'
#include <stdint.h>
#include <stdio.h>
extern int64_t choose(int64_t);
int main(void) {
    printf("%lld %lld\n", (long long)choose(0), (long long)choose(5));
}
C
clang "$dir/driver.c" "$dir/choose.o" -o "$dir/choose"
"$dir/choose"
```

表は各入力 1 回の構造とサイズの観測である。
実行時間やコンパイル時間は測定対象に含めていない。
変換の実装後は、同じ入力とターゲットで基本ブロック数、生成コードサイズ、実行結果を照合し、既存のワークロードで実行時間とコンパイル時間を反復計測する。

## 実装前後の計測を再現する

[計測スクリプト](../../benchmarks/mssa-cfg/measure.sh) は Apple Silicon Mac 上で、二つの release バイナリを交互に実行して IR 数、出力サイズ、コンパイル時間、実行時間を集計する。
比較には同じ Rust ツールチェーンで `CARGO_INCREMENTAL=0 cargo build --release --locked` を実行して作ったバイナリを使う。
実行には Node.js と C コンパイラも必要である。

```sh
sh benchmarks/mssa-cfg/measure.sh /path/to/before/mimoid /path/to/after/mimoid ./mssa-cfg-results
```

第 3 引数にはまだ存在しないディレクトリを指定する。
通常モードはコンパイルを 31 ペア、実行時間を 21 ペアと、同一 Node.js プロセスでの補足計測を行う。
末尾に `--quick` を付けると、コンパイルと実行を 2 ペアずつ行って計測手順と戻り値を確認できる。
出力ディレクトリの `summary.txt` に集計結果、`raw/` に生ログと生成物、通常モードの `choose-paired.json` に補足計測を保存する。

## 参考文献

- [P1] mimoid、`cd073b4` の [条件分岐変換と到達可能性探索](../../src/mssa.rs#L2171)、[デッドコード除去](../../src/mssa.rs#L3226)。2026-12-13 参照。
- [P2] mimoid、`cd073b4` の [IR 集計](../../src/profiler.rs#L183) と [workloads.json](../../benchmarks/workloads.json)、[cyclic_ones.json](../../benchmarks/cyclic_ones.json)。再現入力と実測結果は本文に記載。2026-12-13 確認。
- [P3] mimoid、`cd073b4` の [Wasm 関数本体の生成](../../src/wasm.rs#L4228)、[ホストインポート収集](../../src/wasm.rs#L167)、[分岐時の燃料計量](../../src/wasm.rs#L5688)。2026-12-13 参照。
- [P4] mimoid、`cd073b4` の [AArch64 の分岐時の燃料計量](../../src/native/aarch64.rs#L4748) と [x86_64 の分岐時の燃料計量](../../src/native/x86_64.rs#L4649)。2026-12-13 参照。
