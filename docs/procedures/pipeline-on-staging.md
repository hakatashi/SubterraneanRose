# 受信から集計・通知までの流れを、検証環境で確かめて測る

R2・Queues・集計・D1・通知の流れを変えたときに行う。スクリプトは約1分で終わる。設計は[設計書](../design.md) §17 にある。

`PUT /api/diagnostics/runs/<PC の側のランの ID>` は、この確認のための仮の入口で、**許可したアカウントでログインしていなければ使えない**。MOD 用の API(#17)ができたら置き換える。

## 流れを確かめる

**反映の直後は、数分待ってから始める。** 反映が終わってから1分ほどは、前の版の Worker が応答することがある。

1. ブラウザで検証環境にログインする
2. 開発者ツールで、名前が `better-auth.session_token` で終わる Cookie の、名前と値を控える。**この値でログインした状態になれるので、Issue や PR に貼らない**
3. 次を実行する。履歴に残さないよう、値は `read` で入れる

```bash
cd apps/web
read -rs SESSION_COOKIE && export SESSION_COOKIE   # <名前>=<値> を貼って Enter
node scripts/measure-pipeline.ts https://subrose-dev.hakatashi.com 20
unset SESSION_COOKIE
```

確かめるのは次のとおり。1つでも違えば `FAILED` と出て、終了コードが1になる。

- ログインしていない要求が断られる
- `packages/event-format/samples/` のすべてが、`expected.json` のとおりに集計され、D1 と R2 に入り、通知が届く
- th11 の6面分の大きさのログ(約1.0 MB、約5万行の合成したもの)を20回送り、すべて1回目の試行で集計される。`retried` と出たら、CPU 時間の超過などで再試行されている(Queues の配信の遅れのこともある)。Workers Logs で原因を見る。送信と通知にかかった時間も出る
- 同じランを違う中身で送り直しても、先に届いた生ログが残る
- 壊れたファイルが10秒おきに再試行され、約30秒後に「集計できなかった」になる

## CPU 時間を読む

Cloudflare のダッシュボードで、Worker `subterranean-rose-dev` の Workers Logs を開く。`wrangler tail --format json` でもよいが、取りこぼすことがあるので、受信・集計・通知の件数が送った数と一致したときだけ使う。

- 集計は、Queues から起動した呼び出しである。1回の呼び出しが1ランに当たる。`Analyzed a run` の記録の `bytes` が約98万のものが、6面分のログ
- 呼び出しごとの CPU 時間から、中央値、最大、10ミリ秒を超えた回数を求める。異常終了(CPU 時間の超過など)が無いかも見る
- 受信(`PUT`)の CPU 時間には、ログインの確認の分が含まれる

結果は設計書の付録 D に残す。超過が起きるようなら、有料プランへ切り替えるかを開発者に確認する(設計書 §16.2)。

## 手元で動かす

README の「ログインを手元で動かす」の状態で `pnpm dev` を動かし、`http://localhost:5173` を指定する。Cookie も手元のものを使う。**手元の CPU 時間は、Cloudflare での値の代わりにならない。**
