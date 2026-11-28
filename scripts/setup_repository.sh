#!/usr/bin/env bash
# Configure the GitHub repository as spec/engineering/development-workflow.md (FLU-3, FLU-9) requires.
# Run by the maintainer, once, with an authenticated GitHub CLI (gh auth login).
# Claude sessions cannot run it: their GitHub access does not allow repository settings.
# Usage: scripts/setup_repository.sh OWNER/REPO
set -euo pipefail

repository="${1:?usage: scripts/setup_repository.sh OWNER/REPO}"

echo "Merge settings: squash only, delete the branch on merge (FLU-3.2)"
gh api --method PATCH "repos/$repository" \
  -F allow_squash_merge=true -F allow_merge_commit=false -F allow_rebase_merge=false \
  -F delete_branch_on_merge=true >/dev/null

echo "Labels (FLU-4.1)"
gh label create spec         --repo "$repository" --color 1D76DB --description "Taken by the specification session" --force
gh label create impl         --repo "$repository" --color 0E8A16 --description "Taken by the implementation session" --force
gh label create spec-defect  --repo "$repository" --color D93F0B --description "The specification is ambiguous or incomplete" --force
gh label create cross-module --repo "$repository" --color 5319E7 --description "Affects or comes from Menura or Mergus" --force

echo "Ruleset: protect main (FLU-3.1)"
gh api --method POST "repos/$repository/rulesets" --input - <<'JSON'
{
  "name": "protect-main",
  "target": "branch",
  "enforcement": "active",
  "conditions": {"ref_name": {"include": ["~DEFAULT_BRANCH"], "exclude": []}},
  "rules": [
    {"type": "deletion"},
    {"type": "non_fast_forward"},
    {"type": "required_linear_history"},
    {"type": "pull_request", "parameters": {
      "required_approving_review_count": 0,
      "dismiss_stale_reviews_on_push": true,
      "require_code_owner_review": false,
      "require_last_push_approval": false,
      "required_review_thread_resolution": true
    }}
  ]
}
JSON

echo "Ruleset: protect tags (FLU-3.1)"
gh api --method POST "repos/$repository/rulesets" --input - <<'JSON'
{
  "name": "protect-tags",
  "target": "tag",
  "enforcement": "active",
  "conditions": {"ref_name": {"include": ["~ALL"], "exclude": []}},
  "rules": [{"type": "deletion"}, {"type": "non_fast_forward"}, {"type": "update"}]
}
JSON

echo "Done. Required status checks are added once the CI workflows of 0.1.0 exist (spec/engineering/continuous-integration.md, CIN-1)."
