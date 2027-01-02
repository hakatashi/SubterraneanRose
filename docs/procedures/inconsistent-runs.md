# つじつまの合わないランを探す

残機かパワーの増減を説明できないランを、開発者が一覧にする。考え方は[設計書](../design.md) §8.3 にある。印は記録するだけで、統計からは外していない。

`wrangler login` でログインしておく。対象は `apps/web/wrangler.jsonc` にある D1 で、今は検証環境である。読むだけで、何も変えない。

```bash
cd apps/web
pnpm exec wrangler d1 execute DB --remote --command "
  select id, json_extract(summary, '\$.inconsistencies') as found, json_extract(summary, '\$.kind') as kind,
    json_extract(summary, '\$.cheats.state') as cheats, startedAt
  from run where json_extract(summary, '\$.inconsistencies') > 0 order by startedAt desc limit 50"
```

- 場所と種類は、詳細の `inconsistencies` にある。本人のランなら、API の `/api/runs/<ID>` で見られる。種類の意味は [packages/analysis の README](../../packages/analysis/README.md) にある
- `cheats` が `used` なら、thprac の機能が原因かもしれない
- 版3までの結果には項目が無く、一覧に出ない。[版の古い結果を作り直して](requeue-runs.md)から見る
- **印が付いても、チートとは限らない。** 集計か記録の不具合かもしれないので、先にログを見る
- ほかの人のランを調べるときも、ID や中身を、Issue や PR に書かない
