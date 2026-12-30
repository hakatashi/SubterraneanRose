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
```

1つだけ実行するには、`pnpm --filter @subrose/web test` のように指定する(ほかは `@subrose/sender`、`@subrose/mod`、`@subrose/sections`、`@subrose/event-format`)。`cargo test` や `make -C mod test` でもよい。
MOD のビルドには mingw-w64、テストには Wine が要る。

Node.js と pnpm のバージョンは `.tool-versions` にあり、`asdf install` で入る。pnpm を更新するときは、`package.json` の `packageManager` も合わせる。
Rust のバージョンは `rust-toolchain.toml` にあり、rustup が読む。

## ライセンス

[Apache License 2.0](LICENSE)
