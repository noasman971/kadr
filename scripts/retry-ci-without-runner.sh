#!/usr/bin/env bash
# Starts again the CI jobs that GitHub had no computer for.
#
# When every macOS computer of GitHub is busy, a job waits about 15 minutes, then
# GitHub cancels it: the run counts as failed, and its pull request cannot merge,
# although no test failed. The workflow `retry-ci.yml` calls this script after each
# failed run of the CI.
#
# Usage: retry-ci-without-runner.sh [--dry-run] RUN_ID
#   --dry-run  says what it would do, and starts nothing.
# Needs `gh`, signed in, and GITHUB_REPOSITORY (owner/name).
set -euo pipefail

# What GitHub writes on a job it found no computer for. A job stopped for a newer
# push is cancelled too, with other words. If GitHub changes these words, nothing is
# started again, and the run stays failed as before.
readonly NO_RUNNER_MESSAGE="not acquired by Runner"

# Each attempt waits about 15 minutes for a computer: more than an hour in all.
readonly LARGEST_ATTEMPT=5

dry_run=false
if [[ "${1:-}" == "--dry-run" ]]; then
  dry_run=true
  shift
fi
readonly run_id="${1:?the id of a CI run is missing}"
readonly api="repos/${GITHUB_REPOSITORY:?the repository (owner/name) is missing}"

# Says why nothing is started again, and ends the script without an error.
leave_run_alone() {
  echo "Run $run_id is left alone: $1"
  exit 0
}

# None of these holds a space: Git refuses one in a branch name.
run="$(gh api "$api/actions/runs/$run_id" --jq '[.status, .event, .workflow_id, .run_attempt,
  .head_branch, .head_repository.owner.login // "deleted-fork"] | join(" ")')"
read -r status event workflow_id attempt branch branch_owner <<<"$run"

[[ "$status" == "completed" ]] || leave_run_alone "it is running."

# A real failure is never run again: it would hide a test that fails now and then.
unfinished_jobs="$(gh api "$api/actions/runs/$run_id/jobs?filter=latest&per_page=100" \
  --jq '.jobs[] | select(.conclusion != "success" and .conclusion != "skipped") | "\(.id) \(.conclusion)"')"
[[ -n "$unfinished_jobs" ]] || leave_run_alone "none of its jobs failed."
while read -r job_id conclusion; do
  [[ "$conclusion" == "cancelled" ]] || leave_run_alone "job $job_id failed by itself."
  messages="$(gh api "$api/check-runs/$job_id/annotations" --jq '.[].message')"
  [[ "$messages" == *"$NO_RUNNER_MESSAGE"* ]] || leave_run_alone "job $job_id was stopped."
done <<<"$unfinished_jobs"
echo "GitHub had no computer for $(wc -l <<<"$unfinished_jobs" | tr -d ' ') job(s) of run $run_id."

# Runs of the same branch or pull request replace each other (`concurrency` in
# ci.yml): starting an old one again would stop the newest.
newest_run_id="$(gh api --method GET "$api/actions/workflows/$workflow_id/runs" \
  -f branch="$branch" -f event="$event" -F per_page=1 --jq '.workflow_runs[0].id')"
[[ "$newest_run_id" == "$run_id" ]] || leave_run_alone "a newer run replaced it."

# Nobody waits for the checks of a pull request that is merged or closed.
if [[ "$event" == "pull_request" ]]; then
  open_pull_requests="$(gh api --method GET "$api/pulls" -f state=open \
    -f head="$branch_owner:$branch" --jq length)"
  [[ "$open_pull_requests" != "0" ]] || leave_run_alone "its pull request is closed."
fi

if ((attempt >= LARGEST_ATTEMPT)); then
  echo "::warning::GitHub had no computer for the CI $attempt times: start run $run_id again later."
  exit 0
fi

if [[ "$dry_run" == true ]]; then
  echo "Dry run: attempt $((attempt + 1)) of run $run_id would start."
  exit 0
fi
gh api --method POST "$api/actions/runs/$run_id/rerun-failed-jobs" --silent
echo "Attempt $((attempt + 1)) of run $run_id started."
