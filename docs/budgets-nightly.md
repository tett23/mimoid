# 夜間予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| AArch64 workloads mem_insns | `benchmarks/workloads.json` に対する AArch64 `.text` のメモリアクセス命令数（本） | <= | 1160 | `bin/aarch64-mem-insns` | [ADR 0007 A1](adr/0007-native-linear-scan-regalloc.md), [ADR 0015 I4](adr/0015-known-closure-and-constructor-unboxing.md), [ADR 0021 A2](adr/0021-mutable-arrays-loops-and-exceptions.md) |
| workloads.json Wasm サイズ | `benchmarks/workloads.json` の既定オプション Wasm 出力サイズ（バイト） | <= | 14000 | `bin/workloads-wasm-bytes` | [ADR 0029 A3](adr/0029-reachable-abi-manifest-ctors.md) |
| 反復パース後のヒープ増加 | `adr0131_i3_repeated_parse_reclaims_heap_within_constant_bound` における反復 `__mimoid_drop` 後の `__mimoid_heap_in_use()` 増分（バイト、`0` は `in_use <= baseline` 検証通過） | <= | 0 | `bin/adr0131-heap-delta` | [ADR 0131 A2](adr/0131-auto-force-ffi-return-and-reclaim-remaining-parser-heap.md) |
| peg-hs の構文解析を繰り返したヒープの増加 | peg-hs が作った JSON のパーサーを 20 回動かし、結果を `__mimoid_drop` で落として循環を回収した後の、`__mimoid_heap_in_use()` の最初の回からの増分の最大（バイト） | <= | 0 | `bin/adr0186-heap-delta` | [ADR 0186 A4](adr/0186-erase-haskell-newtype-constructors.md) |
| 循環を作らないプログラムの命令数 | 循環の回収が無い場合に対する、命令数の比（倍） | <= | 1.01 | `bin/adr0209-ratio plain` | [ADR 0209 A3](adr/0209-reclaim-cyclic-lazy-values.md) |
| 書き換えられるセルを使う、循環しないプログラムの命令数 | セルを候補にしない場合に対する、命令数の比（倍） | <= | 1.03 | `bin/adr0209-ratio refs` | [ADR 0209 A5](adr/0209-reclaim-cyclic-lazy-values.md) |
| 大きな生きた値を持つ循環のメモリ | 循環の回収が無い場合に対する、最大のメモリの比（倍） | <= | 1.6 | `bin/adr0209-ratio memory` | [ADR 0209 A7](adr/0209-reclaim-cyclic-lazy-values.md) |
| `B.drop 1` の繰り返しの伸び | 4 万バイトに対する、8 万バイトの CPU 時間の比（倍、5 回の中央値） | <= | 2.5 | `bin/adr0198-drop-ratio` | [ADR 0198 A4](adr/0198-complete-haskell-text-and-bytestring.md) |
| Haskell の `print 1` の mcor の大きさ | `main = print 1` の `--emit mcor` の出力の大きさ（バイト）。上限は、変更の前の 13690 の 1.01 倍 | <= | 13826 | `bin/haskell-print-mcor-bytes` | [ADR 0200 A4](adr/0200-add-nonempty-and-foldable1.md) |
| `Data.Vector` の `map` と `foldl'` の命令数 | 1000 要素の列を作り、`map` し、`foldl'` することを 50 回繰り返す命令数の、リストに対する比（倍） | <= | 1.6 | `bin/adr0206-ratio list` | [ADR 0206 A4](adr/0206-add-haskell-data-vector.md) |
| `Data.Time.Calendar` を使うプログラムのコンパイルの CPU 時間 | `main = print 1` に対する、CPU 時間の比（倍、5 回の中央値） | <= | 2 | `bin/adr0202-calendar-ratio` | [ADR 0202 A4](adr/0202-add-haskell-data-time-and-data-fixed.md) |
| `Data.Binary` で書いて読み戻す命令数の伸び | 2,000 個の `(Int, Maybe Int)` に対する、20,000 個の命令数の比（倍）。100,000 個が 8 MB のスタックで終わらないと、計測が失敗する | <= | 12 | `bin/adr0207-ratio` | [ADR 0207 A5、A6](adr/0207-add-haskell-data-binary.md) |
| `Data.Array` を引く命令数 | `Array Int Int` を 22 万回引く命令数の、段 1 の前の作りを写した配列に対する比（倍）。上限は、段 1 の前の 454.2 百万の 1.15 倍を、写した配列の 393.8 百万で割った値 | <= | 1.32 | `bin/adr0205-ratio boxed` | [ADR 0205 A4](adr/0205-add-haskell-arrays.md) |
| peg-hs の実行時のライブラリの命令数 | JSON を構文解析し、木を CBOR で書く命令数の、`UArray` だけを段 2 の前の作りの写しに替えたものに対する比（倍） | <= | 1.05 | `bin/adr0205-ratio peg-runtime` | [ADR 0205 A5](adr/0205-add-haskell-arrays.md) |
| `Data.Map.Strict` の `insert` の命令数 | 10 万個の鍵を入れる命令数の、ADR の前の `Data.Map` の写しに対する比（倍） | <= | 1.1 | `bin/adr0199-ratio insert` | [ADR 0199 A4](adr/0199-complete-haskell-containers.md) |
| `Data.Map.Strict` の `lookup` の命令数 | 1 万個の鍵を入れて 10 万回引く命令数の、ADR の前の `Data.Map` の写しに対する比（倍） | <= | 1.1 | `bin/adr0199-ratio lookup` | [ADR 0199 A4](adr/0199-complete-haskell-containers.md) |
| `Data.Map.Strict` を使う実行形式の大きさ | `insert` と `lookup` を使う実行形式の大きさから、ADR の前の `Data.Map` の写しを使うものを引いた差（バイト） | <= | 262144 | `bin/adr0199-ratio size` | [ADR 0199 A5](adr/0199-complete-haskell-containers.md) |
| `Data.Map.Strict` を使うプログラムのコンパイルの命令数 | 2 行のプログラムを `--emit mcor` で書き出す命令数（百万）。上限は、構文木を埋め込む前の、macOS での値 | <= | 20518 | `bin/adr0199-ratio compile` | [ADR 0199 A5](adr/0199-complete-haskell-containers.md) |
| peg-hs の実行時のライブラリの命令数（containers） | JSON を構文解析し、木を CBOR で書く命令数の、ADR の前の `Data.Map`、`Data.Set`、`Data.IntSet` の写しを使うものに対する比（倍） | <= | 1.05 | `bin/adr0199-ratio peg-runtime` | [ADR 0199 A6](adr/0199-complete-haskell-containers.md) |
| 指定の無い alex と happy の生成物の命令数 | トークンが 4001 個の式を読む命令数の、`alex -g` と `happy -agc` の生成物に対する比（倍） | <= | 3 | `bin/adr0204-ratio` | [ADR 0204 A5](adr/0204-compile-alex-and-happy-output.md) |
