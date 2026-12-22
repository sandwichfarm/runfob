#!/usr/bin/env bash
# Run from the workspace root with clippy, rustfmt, llvm-tools and cargo-llvm-cov.
set -euo pipefail

platform=$(uname -s)
if [[ "$platform" == Linux ]]; then
    cargo fmt --all --check
    scope=(--workspace)
else
    # Only the setup program and its libraries ship on macOS and Windows.
    scope=(-p runfob-cli -p runfob-devices -p runfob-core -p runfob-github
           -p runfob-media -p runfob-release -p runfob-vault)
fi

cargo clippy --locked "${scope[@]}" --all-features --all-targets -- -D warnings
cargo test --locked "${scope[@]}" --all-features --doc
cargo llvm-cov --locked "${scope[@]}" --all-features --no-fail-fast --no-report

# Preserve the complete report even if the stricter line check below fails.
mkdir -p coverage
cargo llvm-cov report --locked --show-missing-lines | tee coverage/summary.txt
cargo llvm-cov report --locked --lcov --output-path coverage/lcov.info
cargo llvm-cov report --locked --json --summary-only --output-path coverage/files.json
if [[ -n ${GITHUB_STEP_SUMMARY:-} ]]; then
    {
        echo '### Rust coverage'
        echo
        echo 'These totals cover lines, functions and regions. Doc tests run separately. This build does not measure branch coverage.'
        echo
        echo 'The coverage artifact includes LCOV, JSON and a list of uncovered lines.'
        echo
        echo '```'
        sed -n '1,2p; /^TOTAL /p' coverage/summary.txt
        echo '```'
    } >> "$GITHUB_STEP_SUMMARY"
fi

# Require every instrumented Linux workspace or macOS setup line and function.
# Keep Windows results separate until the native device tests cover Win32.
if [[ "$platform" == Linux || "$platform" == Darwin ]]; then
    cargo llvm-cov report --locked --fail-uncovered-lines 0 --fail-uncovered-functions 0 \
        --show-missing-lines "${scope[@]}" | tee coverage/strict.txt
fi
