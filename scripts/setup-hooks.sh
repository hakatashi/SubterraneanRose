#!/bin/bash
# push の前の検査を入れる。clone したら最初に1回実行する。引数は、公開してはならない語の一覧のパス。
#
# worktree からの push でも動くよう、.git の中にフックのフォルダを作り、core.hooksPath を絶対パスで向ける。
# グローバルの core.hooksPath を使っている人のフックは、写し(シンボリックリンク)を通してそのまま動かす。
set -euo pipefail
list=$(realpath -e "${1:?公開してはならない語の一覧のパスを指定する}")
command -v gitleaks >/dev/null || { echo "gitleaks が要る" >&2; exit 1; }
hooks="$(git rev-parse --path-format=absolute --git-common-dir)/subrose-hooks"
rm -rf "$hooks"
mkdir -p "$hooks"
global=$(git config --global --type=path core.hooksPath || true)
if [ -n "$global" ] && [ -d "$global" ]; then
    for f in "$global"/*; do ln -s "$f" "$hooks/"; done
    if [ -e "$hooks/pre-push" ]; then mv "$hooks/pre-push" "$hooks/pre-push.global"; fi
fi
cat > "$hooks/pre-push" <<'HOOK'
#!/bin/bash
set -e
input=$(cat)
python3 "$(git rev-parse --show-toplevel)/scripts/check_public.py" --pre-push <<< "$input"
if [ -x "$0.global" ]; then "$0.global" "$@" <<< "$input"; fi
HOOK
chmod +x "$hooks/pre-push"
git config core.hooksPath "$hooks"
git config subrose.privatePatterns "$list"
echo "フックを入れた: $hooks"
