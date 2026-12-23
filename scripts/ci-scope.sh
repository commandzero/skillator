#!/bin/bash
set -euo pipefail
base=${1:?Usage: scripts/ci-scope.sh BASE HEAD}
head=${2:?Usage: scripts/ci-scope.sh BASE HEAD}
# Compare the actual tested tree with its base. Missing history, such as the
# first push to a branch, must select full validation.
if base=$(git rev-parse --verify --quiet --end-of-options "$base^{commit}") &&
   head=$(git rev-parse --verify --quiet --end-of-options "$head^{commit}") &&
   git diff --quiet --no-renames "$base" "$head" -- \
     ':(exclude,glob)docs/**/*.md' ':(exclude,glob)openspec/**/*.md' \
     ':(exclude)AGENTS.md' ':(exclude)README.md' ':(exclude)CHANGELOG.md' \
     ':(exclude)CONTEXT.md' ':(exclude).github/pull_request_template.md' \
     ':(exclude).github/dependabot.yml'; then
  echo policy
else
  echo all
fi
