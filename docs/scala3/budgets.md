# Scala 3 予算

| 名前 | 指標と単位 | 比較 | 値 | 計測のコマンド | ADR |
| --- | --- | --- | --- | --- | --- |
| Scala 3 100 KB 構文解析時間 | 100 KB 反復 Scala 3 ソースの単独構文解析と下ろしにおける CPU 時間（`user + sys`、ミリ秒） | <= | 45000 | `bin/scala3-parse-ms` | [ADR 0073 I2, A2](../adr/0073-scala3-parser-budget-and-java-library-replacement.md) |
| Scala 3 100 KB 最大 RSS | 100 KB 反復 Scala 3 ソースの単独構文解析と下ろしにおける最大常駐メモリ量（MiB） | <= | 1536 | `bin/scala3-parse-mib` | [ADR 0073 I2, A2](../adr/0073-scala3-parser-budget-and-java-library-replacement.md) |
