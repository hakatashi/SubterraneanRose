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
| `src/life_pieces.rs` | 残機のかけらが、どの攻撃のもので、どうなったか([決定記録 0014](../../docs/decisions/0014-life-piece-outcomes.md)) |
| `src/hits.rs` | 被弾が、喰らいボムとバリアのどちらになったか([決定記録 0015](../../docs/decisions/0015-hits-and-streaks.md)) |
| `src/consistency.rs` | 残機とパワーの増減のつじつま |
| `src/cheats.rs` | thprac の無敵などを使ったか。信じてよい版の範囲もここにある([決定記録 0017](../../docs/decisions/0017-thprac-detection.md)) |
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
| 到達回数 | `passed` が `true` なら1回。`visits` の数ではない |
| 区間の長さ | `length`(フレーム数)。欠けていれば `null` |
| かけら | 区間の `life_piece`。下の表を見る。取り逃しの合計は、面と要約の `life_pieces` |
| スペルカードの取得 | 区間の `spell`。スペルカードでなければ `null`。`captured` が `null` なら、結果が出る前にランが終わったか、分からない |
| 獲得したパワー | `power_gained`。**欠けていれば `null` で、0ではない。** パワーは10フレームごとにしか分からないので、区間の境目では前後にずれることがある |
| 残機とパワーの推移 | 面の `lives`(フレーム、残機、かけら)と `power`(フレーム、値)。変わったときだけ入る。欠けた範囲は `gaps` |
| 終了時の残機 | 面の `lives_at_end`(残機、かけら)。ゲームオーバーでは残機が −1。分からなければ `null` |
| 喰らいボム、バリア | `hits` の `deathbombs`・`shielded`。`unknown` は、どうなったか分からない被弾。**ミスは含まない。** 1回ごとの位置は詳細の `hits`。被弾した時点の区間に数える |
| 喰らいボムだったボム | 詳細の `bombs` の `deathbomb`。`null` なら分からない |
| NB・NMNB | 要約の `nb`・`nmnb`。下の表を見る |
| チート | 要約の `cheats`。下の表を見る。**統計と達成記録に入れるランは、これで選ぶ** |
| 版4までの結果 | `cheats` が無い。「使っていない」として扱わない |
| つじつまの合わない所 | 要約の `inconsistencies`(数)と、詳細の `inconsistencies`(場所と種類)。開発者が見るためのもので、画面には出さない |
| 版3までの結果 | さらに、`hits`・`deathbomb`・`nb`・`nmnb`・`inconsistencies` が無い。0や「なし」として出さない |
| 版2までの結果 | さらに、かけらから終了時の残機までの項目と、要約の `reached`・`extends` が無い。0や「なし」として出さない |
| 部門なし | 要約の `category` が `null`。版1の要約には項目が無い |
| 記録が欠けたか | 要約の `gaps`(欠けた回数)と `skipped`(読めない行の数)、面の `complete` |

`life_piece` の値は次のとおり。取り逃しに数えるのは `timeout`・`previous_timeout`・`uncollected` だけである。

| 値 | 意味 |
| --- | --- |
| `got` | 取った |
| `missed` | ミスで出なかった |
| `timeout` | 時間切れで出なかった |
| `previous_timeout` | 前の攻撃の時間切れのせいで出なかった。合計では `timeout` に含める |
| `uncollected` | 出たのに取らなかった |
| `full` | 残機が上限だったので、取ったか分からず、取っても増えない |
| `unknown` | 分からない。欠けのある面では、通ったか分からない区間もこれにする |
| `null` | かけらの出ない区間。通っていない区間。ミスしないまま、攻撃が終わる前にランが終わった区間 |

`nb` と `nmnb` の `state` は次のとおり。`null` なら判定していない(途中開始、練習、チートを使ったラン、th11 以外)。**「続いた」は、クリアしたという意味ではない。** `end` と合わせて見る。

| 値 | 意味 |
| --- | --- |
| `kept` | ランが終わるまで続いた |
| `broken` | 途切れた。最初の場所が `at`。`maybe_earlier` が `true` なら、その前に記録の欠けがあり、もっと前に途切れていたかもしれない |
| `unknown` | 記録が欠けていて(始まりが欠けた場合を含む)、残った部分には途切れた所が無い |

リプレイの再生では、1面か Extra から始まったものだけを判定する。元が1面や Extra の練習だったかは、区別できない。

`cheats` の `state` は次のとおり。`null` なら、記録 DLL が検出に対応していなかった。

| 値 | 意味 | 統計 |
| --- | --- | --- |
| `none` | 使っていない | 入れる |
| `used` | ゲームオーバーやクリアが決まるまでに、一度でも使った。`names` に、形式の README にある名前が並ぶ | **入れない** |
| `unknown` | 分からない。確かめていない版の thprac、知らない書き換え、または、thprac があって記録が欠けている(異常終了を含む) | 入れる |
| `null` | 記録していない | 入れる |

`inconsistencies` の種類は次のとおり。欠けた所をまたいでは比べない。

| 値 | 意味 |
| --- | --- |
| `lives_lost` | ミスしていないのに、残機かかけらが減った |
| `lives_gained` | ミスしても残機が減らなかった。または、かけら5個分以上が一度に増えた |
| `power_lost` | ボムでもミスでもなく、パワーが減った |
| `power_kept` | ミスしても、またはボムを2回続けて撃っても、パワーが減らなかった |
| `power_range` | パワーが0から上限までの範囲に無い |

区間の表が無い作品では、`sections` が `null` になり、ミスとボムの数だけを数える。扱いの理由は[決定記録 0009](../../docs/decisions/0009-unknown-in-analysis.md)にある。
