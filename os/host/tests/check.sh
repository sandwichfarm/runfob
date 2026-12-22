#!/bin/bash
# Host-independent checks. No privilege, loop devices, USB media or real credentials.
set -euo pipefail
cd "$(dirname "$0")/.."
for file in ./*.sh files/configure tests/check.sh; do bash -n "$file"; done
for file in initramfs/{hook,runfob,boot,policy}; do dash -n "$file"; done
shellcheck ./*.sh files/configure tests/check.sh initramfs/{hook,runfob,boot,policy}
python3 -B tests/test_host.py
