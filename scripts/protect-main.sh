#!/usr/bin/env bash
# Apply the repository settings and `main` branch protection used by sheys-wot.
# Needs `gh` signed in as a repo admin. Branch protection on a free plan only works once the
# repository is public. Safe to re-run: every call is a PUT/PATCH of the full desired state.
#
#   scripts/protect-main.sh                # uses the current repo (gh repo view)
#   scripts/protect-main.sh owner/name
set -euo pipefail

repo="${1:-$(gh repo view --json nameWithOwner --jq .nameWithOwner)}"
echo "Configuring $repo"

# Repository settings: merge commits + squash, no rebase merges (history matches the
# "Merge pull request #N" style), delete head branches, suggest updating stale PR branches.
gh api -X PATCH "repos/$repo" \
  -F has_issues=true \
  -F has_projects=false \
  -F has_wiki=false \
  -F allow_merge_commit=true \
  -F allow_squash_merge=true \
  -F allow_rebase_merge=false \
  -F allow_update_branch=true \
  -F delete_branch_on_merge=true >/dev/null

# Private vulnerability reporting (SECURITY.md points here) and Dependabot security alerts.
gh api -X PUT "repos/$repo/private-vulnerability-reporting" >/dev/null || echo "  (private vulnerability reporting: not available)"
gh api -X PUT "repos/$repo/vulnerability-alerts" >/dev/null || echo "  (vulnerability alerts: not available)"

# The `no-changelog` label the Changelog workflow looks for.
gh label create no-changelog --repo "$repo" --color ededed \
  --description "No user-visible change; skips the CHANGELOG check" 2>/dev/null || true

# main: changes land through pull requests that pass CI. "CI OK" is the single aggregate job in
# .github/workflows/ci.yml. No review count is required (a solo maintainer cannot approve their
# own PR); admins are not enforced so the maintainer can still fix a broken main in an emergency.
gh api -X PUT "repos/$repo/branches/main/protection" --input - >/dev/null <<'JSON'
{
  "required_status_checks": { "strict": false, "checks": [ { "context": "CI OK" } ] },
  "enforce_admins": false,
  "required_pull_request_reviews": {
    "required_approving_review_count": 0,
    "dismiss_stale_reviews": true,
    "require_code_owner_reviews": false
  },
  "restrictions": null,
  "required_conversation_resolution": true,
  "allow_force_pushes": false,
  "allow_deletions": false,
  "required_linear_history": false
}
JSON

echo "Done. main now requires a PR with a green 'CI OK'; force pushes and deletion are blocked."
