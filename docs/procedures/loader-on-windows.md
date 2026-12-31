# ローダーを Windows 実機で確かめる

ローダーか、ローダーと本体の取り決め([mod/README.md](../../mod/README.md))を変えたときに行う。約30分。

下の A・B・D・E で遊んで記録できることは、[専用ランナー](windows-runner.md)で自動で確かめられる。

## 準備

1. PR の CI(`Check`)の成果物 `mod` をダウンロードして展開する
2. **th11 と thcrap のフォルダを複製して使う。** 普段の環境には何も置かない
3. `%LOCALAPPDATA%\throse\versions\` に `1` と `2` のフォルダを作り、それぞれに `throse.dll` を置く
4. `%LOCALAPPDATA%\throse\current.txt` に、1行目 `2`、2行目 `1` と書く

`load_test.exe`・`loader_test.exe`・`fake_recorder.dll` は使わない。

## 構成ごとの確認

構成ごとに、ゲームを起動し、起動直後に `%LOCALAPPDATA%\throse\starts\` に `2` があること、**タイトル画面で20秒ほど待つと消える**ことを見る。1面を少し遊んでから普通に終了する。

| 番号 | 置くもの | 起動の仕方 |
| --- | --- | --- |
| A | ゲームのフォルダに `dinput8.dll` | exe を直接 |
| B | thcrap の `bin` に `throse_thcrap.dll` | thcrap |
| C | 両方 | thcrap |
| D | A と同じ | 起動後に thprac を適用する |
| E | B と同じ | 起動後に thprac を適用する |
| F | A と同じ | VsyncPatch(rev7。あれば rev4 も) |
| G | B と同じ | thcrap から VsyncPatch の exe |

本体が1回だけ動くことは、C の thcrap のログに `throse_thcrap.dll: not used for this game` と出ることで分かる。

## 失敗したときの確認

B2 のほかは A の構成で行う。どの場合も、**ゲームが普通に起動し、エラーが出ない**ことを見る。

| 番号 | 操作 | 期待すること |
| --- | --- | --- |
| B2 | B の構成で起動し、10秒以内に普通に終了する | `starts` に何も残らない |
| H | 起動して数秒のうちに、タスクマネージャーで強制終了する。3回続ける | `starts` の `2` が2バイトになり、3回目は `1` ができる |
| I | `starts` を消し、`versions\2\throse.dll` を適当な文字だけのファイルに変える | `1` が使われる |
| J | `versions` を消す | 何も起きない |
| K | `versions` を戻し、`dinput8.dll` を他の作品のフォルダに置く | 何も起きない。`starts` に何も残らない |

## 片付け

複製したフォルダと `%LOCALAPPDATA%\throse` を消す。
