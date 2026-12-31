#!/bin/bash
# Format all code and apply the safe fixes of the linters. Fails if anything is left that needs a person or an agent.
# With --check, nothing is written.
set -euo pipefail
cd "$(dirname "$0")/.."
ruff=ruff@0.17.8
clang_format=clang-format@23.1.8
mapfile -t cpp < <(git ls-files --cached --others --exclude-standard '*.cpp' '*.h')

case "${1:-}" in
    --check) lint=() format=(--check) clang=(--dry-run --Werror) ;;
    "") lint=(--fix) format=() clang=(-i) ;;
    *) echo "usage: $0 [--check]" >&2; exit 2 ;;
esac

# Run every tool, so that one call shows all problems.
failed=0
run() { "$@" || { echo "failed: $*" | cut -c1-200 >&2; failed=1; }; }

# The linters come first, because their fixes do not care about the layout.
run pnpm exec oxlint --deny-warnings "${lint[@]}"
run pnpm exec oxfmt "${format[@]}"
run uvx "$ruff" check "${lint[@]}"
run uvx "$ruff" format "${format[@]}"
run uvx "$clang_format" "${clang[@]}" "${cpp[@]}"
run cargo fmt "${format[@]}"
exit "$failed"
