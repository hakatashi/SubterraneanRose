# Windows PC の専用ランナーを入れて使う

実 GPU での動作と、thcrap・thprac との同居を、自動で確かめる。[ローダーの手順](loader-on-windows.md)の A・B・D・E に当たる。仕組みは [runner/README.md](../../runner/README.md) にある。

PC の名前、アドレス、パスは、リポジトリ、Issue、PR に書かない。

## いつ使うか

**Wine では分からないことに影響する変更で使う。** 実 GPU と本物のドライバー、本物の thcrap・thprac、等速での長いプレイ、Windows でのプロセスの起動と終了がこれに当たる。

| 変えたもの | 流すテスト |
| --- | --- |
| ローダー、thcrap のプラグイン、画面を出す関数のフック、記録 DLL の初期化と終了の処理 | 既定の4つと `broken`・`crash` |
| 記録 DLL がゲームから読む値、ゲームのスレッドでの処理、書き込みのスレッド | 既定の4つと `crash` |
| ランの始まりと終わりの判定、コンティニュー | `proxy`・`continue`。クリアの判定に触れたら `extra`・`clear` も |
| リプレイの保存 | `crash`・`extra`・`clear` |
| 送信プログラムの起動と終了 | 既定の4つ |
| 自動操作の DLL、`tests.json` | 影響を受けるテスト |
| ランナー | [下の表](#ランナーを変えたときに確かめること) |
| 配布する版を出す前 | すべて |

「既定の4つ」は `proxy`・`thcrap`・`proxy-thprac`・`thcrap-thprac` である。2つ以上の行に当たるときは、合わせたものを流す。

**使わない場合**: 文書、Web、Worker、集計だけの変更。送信プログラムのうち、単体テストで確かめられる部分。コメントや名前の変更など、DLL の動作を変えない整理。

進め方は次のとおり。

1. 先に単体テストと [Wine のシナリオ](scenarios-on-wine.md)を通す。Wine で分かる不具合を、PC で探さない
2. 別の文脈でのレビューをするなら、その指摘を直してから頼む。後で DLL の動作を変えたら、影響するテストを流し直す
3. push して CI が通ったら、テスト名とかかる時間を開発者に伝え、PC の前で承認できるかを確かめてから `request.py` を実行する。承認は30分で切れる
4. 短いテストを先に流す。`extra` と `clear` は、ほかが通ってから頼む
5. 結果を、コミット、失敗した回とその原因も含めて PR に書く。流せなかったら「確かめていないこと」に書く。**流していないのに、実機で確かめたと書かない**

`request.py` は、`crash`・`extra`・`clear` の結果が届くと、自動で開発機の Wine を動かす。ほかのシナリオと重ならないようにする。

## 導入(1回だけ)

### 開発機

1. `serve.py` を、リポジトリの外に写す。作業ツリーのものを直接使うと、ブランチを切り替えたときに変わってしまう

```bash
install -D -m 755 runner/host/serve.py ~/.local/lib/subrose-runner/serve.py
mkdir -p ~/.local/share/subrose-runner
```

2. PC で作った公開鍵(次の節)を、`~/.ssh/authorized_keys` に次の形の1行で足す。`<ホーム>` は絶対パスにする

```text
restrict,command="python3 -I <ホーム>/.local/lib/subrose-runner/serve.py <ホーム>/.local/share/subrose-runner" ssh-ed25519 AAAA… subrose-runner
```

### Windows PC

1. 専用の鍵を作る。常駐中に使うので、パスフレーズは付けない

```powershell
ssh-keygen -t ed25519 -f $HOME\.ssh\subrose-runner -C subrose-runner
```

2. `$HOME\.ssh\config` に足す。**`IdentitiesOnly` を忘れると、普段の鍵が使われる**

```text
Host subrose-runner
    HostName <開発機>
    User <ユーザー名>
    IdentityFile ~/.ssh/subrose-runner
    IdentitiesOnly yes
```

3. `ssh subrose-runner next` を実行し、ホスト鍵を確かめて受け入れる。何も表示されずに終わればよい。`ssh subrose-runner` だけなら `refused` と出る
4. CI(`Check`)の成果物 `runner` の `subrose-runner.exe` を、新しいフォルダに置く。**テストで1 GB ほど使う**
5. 同じフォルダに `runner.json` を書く。元のフォルダは読むだけで、変えない

```json
{
  "host": "subrose-runner",
  "game": "C:\\…\\th11",
  "thcrap": "C:\\…\\thcrap",
  "thcrap_config": "ja.js",
  "thprac": "C:\\…\\thprac.exe"
}
```

ゲームは、ウィンドウで動く設定にしておく。`thcrap_config` は、thcrap の `config` フォルダにある構成の名前である。

## 使う

1. PC で `subrose-runner.exe` を開いておく。管理者として実行しない
2. 開発機で、CI が通ったコミットをチェックアウトして実行する

```bash
runner/host/request.py                     # A・B・D・E の4つ
runner/host/request.py proxy broken        # 選んだものだけ
runner/host/request.py --commit <コミット>
```

3. PC に出た画面で、コミットとテスト名を確かめて「OK」を押す

| テスト | [ローダーの手順](loader-on-windows.md)の番号 |
| --- | --- |
| `proxy` | A |
| `thcrap` | B |
| `proxy-thprac` | D |
| `thcrap-thprac` | E |
| `continue` | なし。ゲームオーバーでコンティニューし、別のランとして記録されることを見る |
| `broken` | 壊した DLL を使う。ゲームが普通に動き、かつ、記録が無いことに気づければ成功 |
| `crash` | なし。1面の途中で異常終了させ、リプレイの途中経過が残ることを見る |
| `extra` | なし。無敵で Extra をクリアし、自動で保存したリプレイを、ゲームで保存したものと比べる。約20分かかる |
| `clear` | なし。`extra` と同じことを、通しのクリアで行う。約45分かかる |

`crash`・`extra`・`clear` は名前を書いたときだけ流れる。結果が届いた後、リプレイを開発機の Wine で最後まで再生して比べるので、[シナリオの手順書](scenarios-on-wine.md)の準備が要る。

ほかのテストは、1面を動かずにショットだけでゲームオーバーまで進み、タイトルに戻って終わる(`broken` と `continue` は、ポーズからタイトルに戻る)。結果は `~/.local/share/subrose-runner/results/<仕事>/` に残る。`snapshot/` の画面も目で見る。

### ゲームがロード画面で止まったとき

**MOD が無くても起きる。** th11 を NVIDIA の GPU で動かすと、ロード画面の181フレーム目に、`Present` の中でドライバーの応答を待ったまま止まることがある。この MOD も thprac も入れずに30回起動して2回止まり、記録 DLL を入れた30回では止まらなかった(2027-01-01)。ゲームはこのとき、複数のスレッドから使う設定になっていない Direct3D の画像を、別のスレッドから解放する。これがドライバーの処理と競合していると見ているが、確かめていない。

自動操作が始まる前に止まったら、ランナーがゲームを起動し直す(2回まで)。`request.py` が `froze … while loading` と回数を出すので、**テストが `ok` でも見る**。

**上の割合より明らかに多いときや、ほかの場所で止まったときは、MOD の不具合かもしれない。** 起動し直される前(約40秒以内)に、32 bit 版のタスクマネージャー(`C:\Windows\SysWOW64\taskmgr.exe`)の「詳細」で `th11.exe` のダンプを取って調べる。ダンプにはゲームのデータと PC のパスが入っているので、公開しない。

### ほかの 3D ゲームを終了すると、th11 が落ちる

テストの間は、ほかの 3D ゲームを起動・終了しない。終了した時に th11 がアクセス違反(`exit 0xc0000005`)で落ちることが、2回続けてあった(2027-01-02。どちらも `th11.exe+0x2b55a`)。

画面を出す処理が失敗すると、th11 は Direct3D のデバイスを作り直す。このとき成功したかを確かめずに、作れなかった画像を使うので落ちる。落ちる場所はゲーム本体の中で、この MOD はデバイスを操作していない。MOD を入れずに再現するかは試していない。落ちても、リプレイは途中経過が残る。

## 止める

- 動いているテスト: **Ctrl+Alt+End**。ゲーム、thprac、thcrap、送信プログラムがすべて終わる
- ランナー: 窓を閉じる。動いているテストも終わる
- 待っている仕事: 開発機の `request.py` を Ctrl+C で止める

## 更新する

PC の `subrose-runner.exe` と、開発機に写した `serve.py` を、手で置き換える。テストや自動操作の DLL を変えただけなら、要らない([runner/README.md](../../runner/README.md))。PC で動いている版は、窓の1行目と、結果の `runner` に出る。

## 消す

1. PC で、ランナーを閉じてフォルダを消す。`$HOME\.ssh\subrose-runner` と `.pub`、`config` の `Host subrose-runner` も消す
2. 開発機で、`authorized_keys` の1行、`~/.local/lib/subrose-runner`、`~/.local/share/subrose-runner` を消す

レジストリ、スタートアップ、サービスには何も登録しない。

## ランナーを変えたときに確かめること

| 操作 | 期待すること |
| --- | --- |
| 4つのテストを流す | すべて `ok`。画面にゲームだけが写っている |
| `broken` を流す | `ok` |
| `clear` を流し、PC に触らずに待つ | `ok`。途中で画面が消えず、スリープもしない |
| 承認の画面で「キャンセル」を押す。別の回では、放っておく | `not approved`。`work` に何もできない |
| `request.py` が待っている間に、`queue/<仕事>/mod.zip` の末尾に1文字足してから承認する | ハッシュが違うと断られる。ゲームは起動しない |
| テスト中に Ctrl+Alt+End を押す。別の回では、ランナーの窓を閉じる | タスクマネージャーに、`th11.exe`・`thprac.exe`・`throse-sender.exe` が残らない |
| 前後で、普段の `%LOCALAPPDATA%\throse`、`%APPDATA%\throse`、`%APPDATA%\thprac`、元のゲームと thcrap のフォルダを比べる | 変わっていない |
| 結果のフォルダを、PC のユーザー名とパスで検索する | 見つからない |
