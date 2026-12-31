#!/usr/bin/env bash
# Open a pull request when the original project has commits this fork lacks.
# Run by .github/workflows/upstream.yml from a clean, full checkout of master.
set -euo pipefail
cd "$(dirname "$0")/.."
upstream=${UPSTREAM:-https://github.com/RCGV1/Meshtastic-SAME-EAS-Alerter}
fail() { echo "::error::$*"; exit 1; }

git fetch -q --no-tags "$upstream" master
tip=$(git rev-parse FETCH_HEAD)
if git merge-base --is-ancestor "$tip" HEAD; then echo "Up to date with the original project."; exit 0; fi

# One branch for each upstream version, so a closed proposal is not opened again
# and work pushed to an open one is never overwritten.
branch=upstream-${tip:0:10}
if [[ -n $(gh pr list --state all --head "$branch" --json number --jq '.[].number') ]]; then
    echo "Already proposed as $branch."
    exit 0
fi
count=$(git rev-list --count "HEAD..$tip")
commits=$(git log --max-count=50 --no-merges --format='- %h %ad %an: %s' --date=short "HEAD..$tip")
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"

git checkout -q -B "$branch"
if git merge -q --no-edit -m "Merge upstream ${tip:0:10}" "$tip"; then
    clean=1
    title="Upstream changes: $count new"
    advice='These merge without conflicts. Wait for the **Checks** run on this branch to pass, and check that anything new in alert sending also works for MeshCore.'
else
    clean=0
    git merge --abort
    git reset -q --hard "$tip"
    title="Upstream changes: $count new, with conflicts"
    advice='**These conflict with changes in this fork, so someone has to merge them by hand.** Do not use "Discard commits" under Sync fork, which would delete the changes made in this fork.'
fi
git push -q origin "$branch" ||
    fail "Upstream has $count new commits, but the branch could not be pushed. GitHub blocks this when upstream edits workflow files. Merge $tip by hand."

gh pr create --base master --head "$branch" --title "$title" --body-file - <<TEXT || fail "Created $branch but could not open a pull request. Under Settings, Actions, General, allow GitHub Actions to create pull requests. Then delete the branch and run this again."
The original project has $count new commit(s).

$advice

When merging, choose **Create a merge commit**, not squash or rebase. Otherwise the same changes are proposed again.

$commits

Compare: $upstream/compare/$(git merge-base origin/master "$tip")...$tip
TEXT
# Pull requests opened by a workflow do not start other workflows on their own.
if (( clean )); then gh workflow run check.yml --ref "$branch"; fi
