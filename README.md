# SubterraneanRose — 東方ラントラッカー

東方Project の原作を遊んだ記録をランごとに自動で残し、上達のために振り返るための MOD「throse」とウェブサービス。

**開発中で、まだ使えるものはありません。** 最初の対象は、東方地霊殿(th11)と東方風神録(th10)です。

*SubterraneanRose (Touhou Run Tracker) is a mod and web service that automatically records your Touhou runs and helps you review them. It is under development and not usable yet.*

- 設計: [docs/design.md](docs/design.md)
- 不具合の報告や提案は Issue へお願いします。プルリクエストは受け付けていません

東方Project は上海アリス幻樂団の作品です。このプロジェクトは二次創作で、原作者とは関係ありません。ゲームのデータは含みません。

## 開発

```bash
scripts/setup-hooks.sh <公開してはならない語の一覧>   # clone したら最初に1回。push の前の検査を入れる
python3 -m unittest discover -s scripts             # 検査スクリプトのテスト
python3 scripts/check_docs.py                       # 文書の検査
python3 scripts/check_messages.py                   # 画面の文言が、日本語・英語・中国語でそろっているか

python3 scripts/check_versions.py                   # pnpm のバージョンが、2つのファイルで一致しているか

pnpm install     # 最初に1回
pnpm dev         # ウェブの画面と API の開発用サーバーをまとめて起動する。http://localhost:5173 を開く
pnpm test        # ウェブ・送信プログラム・MOD・区間の表・イベントログの形式のテストをまとめて実行する
pnpm build       # ウェブ・送信プログラム・MOD をまとめてビルドする
pnpm typecheck   # ウェブの型の検査
pnpm format      # 全言語のコードを整形し、linter にかける。--check を付けると書き換えない。uv が要る
```

1つだけ実行するには、`pnpm --filter @subrose/web test` のように指定する(ほかは `@subrose/sender`、`@subrose/runner`、`@subrose/mod`、`@subrose/sections`、`@subrose/analysis`、`@subrose/event-format`)。`cargo test` や `make -C mod test` でもよい。
MOD のビルドには mingw-w64、テストには Wine が要る。ウェブのビルドとテストは、集計の WASM を作るので Rust も要る。

Node.js と pnpm のバージョンは `.tool-versions` にあり、`asdf install` で入る。pnpm を更新するときは、`package.json` の `packageManager` も合わせる。
Rust のバージョンは `rust-toolchain.toml` にあり、rustup が読む。

### ログインを手元で動かす

ログインに関わらない開発には要らない。

```bash
cp apps/web/.dev.vars.example apps/web/.dev.vars   # 手元用の OAuth クライアントの値を書く
cd apps/web
pnpm exec wrangler d1 migrations apply subterranean-rose-dev --local   # 手元の DB に表を作る
```

http://localhost:5173/login を開く。Google と Discord に登録する戻り先は `http://localhost:5173/api/auth/callback/google` と `…/discord`。

### 検証環境

`main` で CI が通ると、https://subrose-dev.hakatashi.com に自動で反映される。ログインできるのは許可したアカウントだけ。ログイン後の「動作を確認する」で、R2・Queues・Durable Objects がつながっているかを確かめられる。

- PC の紐付けから集計・通知までの流れは、[手順](docs/procedures/pipeline-on-staging.md)に従って確かめ、CPU 時間を測る
- 「集計待ち」のまま止まったランや、集計に失敗したランは、[手順](docs/procedures/requeue-runs.md)に従って積み直す
- Cloudflare の API トークンは、GitHub の Environment `staging` に置く。権限は Workers Scripts・D1・Queues の編集と、R2 の読み取り
- Worker の秘密の値は `wrangler secret put <名前>` で登録する。必要な名前は `apps/web/wrangler.jsonc` の `secrets` にある。足りなければデプロイが失敗する
- Better Auth の設定を変えて表が変わるときは、`node scripts/generate-migration.ts` で移行の SQL を作る

## ライセンス

[Apache License 2.0](LICENSE)
