# PC の紐付けから集計・通知までの流れを、検証環境で確かめて測る

PC の紐付けと、R2・Queues・集計・D1・通知の流れを変えたときに行う。スクリプトは約1分で終わる。1回で約7 MB を送るので、1日の上限(50 MB)までに動かせるのは約7回である。設計は[設計書](../design.md) §12.3・§17 にある。

スクリプトは、送信プログラムと承認ページの代わりに自分で PC を紐付け、受け取ったトークンで `PUT /v1/runs/<PC の側のランの ID>` に送り、最後にトークンを取り消す。途中で止めたときは、`/devices` に残った `measure-pipeline …` を手で取り消す。

## 流れを確かめる

**反映の直後は、数分待ってから始める。** 反映が終わってから1分ほどは、前の版の Worker が応答することがある。

1. ブラウザで検証環境にログインする
2. 開発者ツールで、名前が `better-auth.session_token` で終わる Cookie の、名前と値を控える。**この値でログインした状態になれるので、Issue や PR に貼らない**
3. 次を実行する。履歴に残さないよう、値は `read` で入れる

```bash
cd apps/web
read -rs SESSION_COOKIE && export SESSION_COOKIE   # <名前>=<値> を貼って Enter
node scripts/measure-pipeline.ts https://subrose-dev.hakatashi.com https://throse-dev.hakatashi.com 20
unset SESSION_COOKIE
```

確かめるのは次のとおり。1つでも違えば `FAILED` と出て、終了コードが1になる。

- 承認の前はトークンを受け取れず、標準の引き換えは塞がれている
- トークンで画面用の API を呼べない。トークンの無い要求と、ログインのセッションだけの要求では送れない。取り消した後は送れない
- `packages/event-format/samples/` のすべてが、`expected.json` のとおりに集計され、D1 と R2 に入り、通知が届く
- th11 の6面分の大きさのログ(約1.0 MB、約5万行の合成したもの)を20回送り、すべて1回目の試行で集計される。`retried` と出たら、CPU 時間の超過などで再試行されている(Queues の配信の遅れのこともある)。Workers Logs で原因を見る。送信と通知にかかった時間も出る
- 途中で切れたログは断られ、同じランを正しく送り直せる。同じログの再送は同じ ID で成功し、違う中身の再送は 409 で断られて、先に届いた生ログが残る
- リプレイは、ログの無いランには送れず、途中で切れたものは断られる。同じものの再送は成功し、違うものは 409 で断られて、先に届いたものをダウンロードできる。ログインしていなければダウンロードできない
- 壊れたファイルが10秒おきに再試行され、約30秒後に「集計できなかった」になる

## 紐付けの画面を確かめる

1. `curl -X POST https://throse-dev.hakatashi.com/v1/device/code` を実行し、応答の `verificationUrl` をブラウザで開く
2. 応答の `userCode` と同じコードが画面に出ることを確かめ、許可する
3. 10分以内に `curl --json '{"deviceCode":"<応答の deviceCode>"}' https://throse-dev.hakatashi.com/v1/device/token` を実行する。`throse_` で始まるトークンが返る
4. `/devices` に出た PC を取り消す

## CPU 時間を読む

Cloudflare のダッシュボードで、Worker `subterranean-rose-dev` の Workers Logs を開く。`wrangler tail --format json` でもよいが、取りこぼすことがあるので、受信・集計・通知の件数が送った数と一致したときだけ使う。

- 集計は、Queues から起動した呼び出しである。1回の呼び出しが1ランに当たる。`Analyzed a run` の記録の `bytes` が約98万のものが、6面分のログ
- 呼び出しごとの CPU 時間から、中央値、最大、10ミリ秒を超えた回数を求める。異常終了(CPU 時間の超過など)が無いかも見る
- 受信(`PUT`)の CPU 時間には、トークンの確認の分が含まれる

結果は設計書の付録 D に残す。超過が起きるようなら、有料プランへ切り替えるかを開発者に確認する(設計書 §16.2)。

## 手元で動かす

README の「ログインを手元で動かす」の状態で `pnpm dev` を動かし、2つの送り先の両方に `http://localhost:5173` を指定する。Cookie も手元のものを使う。**手元の CPU 時間は、Cloudflare での値の代わりにならない。**
