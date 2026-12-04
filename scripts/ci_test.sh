#!/usr/bin/env bash
# `cargo test` over the arguments, for a hosted runner: named test failures always fail CI.
# Each failed test is still run alone as a diagnostic so the log shows whether it failed on its
# own or because parallel tests share state. Only a test binary that crashes without naming a
# failed test (e.g. a software-adapter SIGSEGV under multi-threaded rendering) is retried whole
# once.
set -uo pipefail

log=$(mktemp)
cargo test --no-fail-fast "$@" 2>&1 | tee "$log" && exit 0

# After a binary's tests cargo names it: "to rerun pass `-p or-io --lib`". A binary that failed and
# names no test (and is not a doctest) died without a test verdict and is listed with no name so it
# can be retried whole once. Doctests and named test failures are never masked.
awk '
  /^test .* \.\.\. FAILED$/ { failed[n++] = $2 }
  /to rerun pass `/ {
    sub(/.*to rerun pass `/, ""); sub(/`.*/, "")
    if ($0 ~ /--doc/) print $0 "\t<doctest>"
    else if (n == 0) print $0 "\t"
    else for (i = 0; i < n; i++) print $0 "\t" failed[i]
    n = 0
  }' "$log" > "$log.again"

# Red with no binary named: the build failed.
[ -s "$log.again" ] || exit 1

red=0
while IFS=$'\t' read -r target name; do
  # A binary that died is run again whole, once: the app's tests draw on the software adapter
  # from several threads, and a process of them has died of a SIGSEGV that the next run did not see.
  if [ -z "$name" ]; then
    echo "::group::again, whole: $target"
    # shellcheck disable=SC2086 # the target is cargo's own words, several arguments
    if ! cargo test $target; then
      echo "::error::$target failed twice and names no test to run again"
      red=1
    fi
    echo "::endgroup::"
    continue
  fi
  # Named test failures and doctest failures always fail CI; never mask a parallel failure as green.
  red=1
  if [ "$name" = "<doctest>" ]; then
    echo "::error::$target had a doctest failure"
    continue
  fi
  echo "::group::diagnose alone: $name"
  # shellcheck disable=SC2086 # the target is cargo's own words, several arguments
  if cargo test $target -- --exact "$name"; then
    echo "::error::$target: $name failed in parallel and passed alone — shared state between parallel tests fails CI"
  else
    echo "::error::$target: $name failed"
  fi
  echo "::endgroup::"
done < "$log.again"
exit $red
