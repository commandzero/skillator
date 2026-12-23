#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
scope="$PWD/scripts/ci-scope.sh"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
cd "$scratch"
git init --quiet
git config user.name 'CI Scope Test'
git config user.email 'ci-scope@example.invalid'
git config core.hooksPath /dev/null
commit() {
  git add -A
  git -c commit.gpgSign=false commit --quiet -m "$1"
}
expect() {
  local expected=$1 base=$2 actual
  actual=$(bash "$scope" "$base" HEAD)
  if [[ "$actual" != "$expected" ]]; then
    printf 'Expected %s for %s..HEAD, got %s\n' "$expected" "$base" "$actual" >&2
    exit 1
  fi
}

mkdir -p docs/nested .github/workflows openspec tools
touch tools/validator.rs openspec/config.yaml .github/workflows/ci.yaml
commit base
base=$(git rev-parse HEAD)
expect policy "$base"
expect all 0000000000000000000000000000000000000000

touch 'docs/nested/guide with spaces.md' .github/dependabot.yml openspec/proposal.md
commit documentation
expect policy "$base"
docs=$(git rev-parse HEAD)

for path in .github/workflows/ci.yaml openspec/config.yaml tools/validator.rs; do
  previous=$(git rev-parse HEAD)
  echo change >> "$path"
  commit "$path"
  expect all "$previous"
done

previous=$(git rev-parse HEAD)
git mv tools/validator.rs docs/validator.md
commit 'move validator into docs'
expect all "$previous"
expect all "$docs"
echo 'CI scope fixtures passed'
