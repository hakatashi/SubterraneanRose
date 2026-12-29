#!/bin/bash
# Install the pre-push check. Run once after cloning. The argument is the path to the list of forbidden words.
#
# The hooks live in a folder inside .git, and core.hooksPath points to it with an absolute path, so that
# they also run for pushes from a worktree. Hooks from a global core.hooksPath keep working via symlinks.
set -euo pipefail
list=$(realpath -e "${1:?specify the path to the list of forbidden words}")
command -v gitleaks >/dev/null || { echo "gitleaks is required" >&2; exit 1; }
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
echo "Installed hooks: $hooks"
