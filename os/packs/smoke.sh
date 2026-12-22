#!/bin/bash
# Called in a private mount, PID and network namespace by build.py.
set -euo pipefail

work=$1
shift
root=$work/check
mkdir "$root" "$work/empty" "$work/state"

exercise() {
    local lower="$work/worker" name
    for name in "$@"; do
        if [[ $name != worker ]]; then
            lower="$work/$name:$lower"
        fi
    done
    printf 'Checking read-only worker with %s\n' "$*"
    mount -t overlay overlay -o "ro,nodev,nosuid,lowerdir=$work/empty:$lower" "$root"
    mount -t proc proc -o nosuid,nodev,noexec "$root/proc"
    mount -t tmpfs tmpfs -o size=1M,mode=755 "$root/dev"
    for name in null zero random urandom; do
        touch "$root/dev/$name"
        mount --bind "/dev/$name" "$root/dev/$name"
    done
    mkdir "$root/dev/shm"
    for name in tmp home/runner dev/shm; do
        mount -t tmpfs tmpfs -o nosuid,nodev,size=256M,mode=1777 "$root/$name"
    done
    if [[ -d $work/worker/opt/actions-runner ]]; then
        # Match the slot's writable runner directory. The listener must be
        # able to create _diag and JIT state without an administrator.
        mount -t tmpfs tmpfs -o nosuid,nodev,size=32M "$work/state"
        mkdir "$work/state/upper" "$work/state/work"
        chown 61001:61001 "$work/state/upper"
        mount -t overlay overlay \
            -o "nodev,nosuid,lowerdir=$work/worker/opt/actions-runner,upperdir=$work/state/upper,workdir=$work/state/work" \
            "$root/opt/actions-runner"
    fi
    chroot --userspec=61001:61001 --groups=61001 "$root" /usr/bin/env -i \
        HOME=/home/runner LANG=C.UTF-8 CARGO_HOME=/home/runner/.cargo \
        PATH=/opt/node/bin:/opt/rust/bin:/usr/local/bin:/usr/bin:/bin \
        /bin/bash -seu -o pipefail -- "$@" <<'GUEST'
cd /tmp
git --version
curl --version
python3 -c 'import json, ssl, pathlib, urllib.request'
test -s /etc/ssl/certs/ca-certificates.crt
for name; do
    case "$name" in
        worker)
            test ! -L /opt/actions-runner/bin/Runner.Listener
            /opt/actions-runner/bin/Runner.Listener --version
            ;;
        node)
            node --version
            npm --version
            pnpm --version
            yarn --version
            ;;
        python)
            pip --version
            python -m venv /tmp/test-venv
            /tmp/test-venv/bin/pip --version
            uv --version
            ;;
        rust)
            cargo --version
            rustfmt --version
            cargo clippy --version
            printf '%s\n' 'fn main() { println!("rust ok"); }' > test.rs
            rustc test.rs -o rust-test
            ./rust-test
            ;;
        native)
            make --version
            cmake --version
            pkg-config --version
            printf '%s\n' 'int main(void) { return 0; }' > test.c
            cc test.c -o c-test
            ./c-test
            c++ test.c -o cpp-test
            ./cpp-test
            ;;
        *) exit 2 ;;
    esac
done
GUEST
    umount --recursive "$root"
    if [[ -d $work/state/upper ]]; then
        umount "$work/state"
    fi
}

for bundle; do
    exercise "$bundle"
done
if (($# > 1)); then
    exercise "$@"
fi
