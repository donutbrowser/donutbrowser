#!/usr/bin/env bash
# Runs every JavaScript suite that `pnpm test` runs, without the Rust ones
# (test.yml runs those in their own jobs) and without test:sync-e2e (it needs
# an S3 server). The list is read from package.json, so a suite added there
# upstream is picked up without editing this file. Then the tests of the JFT
# scripts, which `pnpm test` does not list.
#
#   bash .github/scripts/run-js-tests.sh
set -euo pipefail

# A read loop rather than mapfile, so macOS's bash 3.2 runs it too.
suites=()
while IFS= read -r suite; do
  [ -n "$suite" ] && suites+=("$suite")
done < <(node -p '
  JSON.parse(require("node:fs").readFileSync("package.json", "utf8"))
    .scripts.test.split("&&")
    .map((s) => s.trim().replace(/^pnpm (run )?/, ""))
    .filter((s) => !/^test:(rust|donut-sync|sync-e2e)\b/.test(s))
    .join("\n")')

if [ "${#suites[@]}" -eq 0 ]; then
  echo "No JavaScript suites found in package.json" >&2
  exit 1
fi

failed=()
for suite in "${suites[@]}"; do
  echo "::group::${suite}"
  if ! pnpm run "$suite"; then
    failed+=("$suite")
  fi
  echo "::endgroup::"
done

echo "::group::JFT scripts"
shopt -s nullglob
jft_tests=(scripts/jft/*.test.mjs .github/scripts/*.test.mjs)
if [ "${#jft_tests[@]}" -gt 0 ] && ! node --test "${jft_tests[@]}"; then
  failed+=("JFT scripts")
fi
echo "::endgroup::"

if [ "${#failed[@]}" -gt 0 ]; then
  echo "::error::Failed suites: ${failed[*]}"
  exit 1
fi
echo "All ${#suites[@]} suites and the JFT script tests passed"
