#!/usr/bin/env bash
# Fails when the commits on HEAD since it left BASE change what ships in a
# release but add no changeset.
#
#   scripts/check-changeset.sh BASE [HEAD]
set -euo pipefail

base=${1:?usage: check-changeset.sh BASE [HEAD]}
head=${2:-HEAD}

shipped='^(crates/|web/|packaging/|Cargo\.(toml|lock)$|\.goreleaser\.yml$)'
unshipped='(^crates/[^/]+/tests/|\.test\.tsx?$|^web/src/test-)'
changeset='^\.changeset/.+\.md$'

files=$(git diff --name-only "$base...$head" | grep -Ev "$unshipped" || true)
if ! grep -Eq "$shipped" <<<"$files"; then
  echo "No change to what ships in a release; no changeset needed."
  exit 0
fi

notes=$(git diff --name-only --diff-filter=ACMR "$base...$head" | grep -E "$changeset" | grep -v '^\.changeset/README\.md$' || true)
if [ -n "$notes" ]; then
  printf 'Changeset found:\n%s\n' "$notes"
  exit 0
fi

echo "This change touches what ships in a release but has no changeset:"
grep -E "$shipped" <<<"$files" | sed 's/^/  /'
echo
echo "Run 'npm run changeset' and commit the .changeset/*.md it writes."
echo "If users see no difference, such as a refactor or a test, add the"
echo "no-changeset label to the pull request instead."
exit 1
