# 集計

生のイベントログ([形式](../event-format/README.md))を読んで集計する Rust のライブラリ。WASM にして、Worker(`apps/web`)で動かす。
考え方は[設計書](../../docs/design.md) §6.1・§7.3・§17.1、Rust で書く理由は[決定記録 0008](../../docs/decisions/0008-analysis-in-rust.md)にある。

- **入出力、時刻、順序の決まらないコレクションを持ち込まない。** 同じログから、常に同じ結果を出す
- **結果が変わる変更では、必ず版(`VERSION`)を上げる。** 区間の表(`packages/sections/`)を変えたときも同じ。詳細は版ごとに別の場所に保存されるので、上げずに変えると、古い要約と新しい詳細が組になりうる。新しいログの形式に対応したときも上げる。上げないと、読めなかったランが集計し直されない
- 版を上げたら、`apps/web/worker/analysis.ts` の `ANALYSIS_VERSION` も同じ値にする(違えばテストが失敗する)。反映した後に、[古い結果を作り直す](../../docs/procedures/requeue-runs.md)
- 結果の形を変えたら、`apps/web/worker/analysis.ts` の型も直す

| ファイル | 内容 |
| --- | --- |
| `src/log.rs` | ログの読み取り |
| `src/sections.rs` | 命令の位置から区間を求める |
| `src/lost_bombs.rs` | 逸失ボムの計算 |
| `src/category.rs` | 部門の ID([決定記録 0012](../../docs/decisions/0012-category-id.md)) |
| `src/stage.rs` | 1つの面の集計 |
| `src/lib.rs` | 全体の流れと、結果の形 |
| `src/ffi.rs` | Worker から呼ぶ窓口 |
| `golden/` | 手で確かめた正解データ([説明](golden/README.md)) |

## 結果の読み方

| 知りたいこと | 読むところ |
| --- | --- |
| 通らなかった区間 | `passed` が `false`。`null` なら、記録が欠けていて分からない |
| 0回 | `passed` が `true` で、回数が0。`incomplete` が `true` なら、数え落としているかもしれない |
| 逸失ボム | `lost_bombs.known`。`unknown_misses` が0でなければ、求められなかったミスがあり、実際はもっと多いかもしれない |
| 区間が分からないミスとボム | 面の `unassigned`。面とランの合計には含まれる |
| 中ボス戦の裏で過ぎた道中 | `hidden`。通ったこと(`visits`)には数えない |
| 部門なし | 要約の `category` が `null`。版1の要約には項目が無い |
| 記録が欠けたか | 要約の `gaps`(欠けた回数)と `skipped`(読めない行の数)、面の `complete` |

区間の表が無い作品では、`sections` が `null` になり、ミスとボムの数だけを数える。扱いの理由は[決定記録 0009](../../docs/decisions/0009-unknown-in-analysis.md)にある。
