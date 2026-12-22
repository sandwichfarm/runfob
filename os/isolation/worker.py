"""Unprivileged PID 1 and job-start hook inside one runfob worker.

The host creates /opt/runfob and all its directory entries. The only writable
files there are bounded, untrusted status reports. The registration arrives
through a separate read-only FIFO before any workflow code can run.
"""
import base64
import os
import select
import signal
import socket
import ssl
import stat
import struct
import subprocess
import sys
import time
from pathlib import Path

CHANNEL = Path("/opt/runfob")
RUNNER = Path("/opt/actions-runner")
LISTENER = RUNNER / "bin/Runner.Listener"
MAX_JIT = 96 * 1024
# Fixed wire size avoids parsing arbitrary structured data in the host process.
JOB_RECORD = struct.Struct("!QI208s128s128s256s64s")
ENV = {
    "HOME": "/home/runner",
    "USER": "runner",
    "LOGNAME": "runner",
    "LANG": "C.UTF-8",
    "PATH": "/opt/node/bin:/opt/rust/bin:/usr/local/bin:/usr/bin:/bin",
    "CARGO_HOME": "/home/runner/.cargo",
    "ACTIONS_RUNNER_HOOK_JOB_STARTED": "/opt/runfob/job.sh",
}


def report(name, payload):
    flags = os.O_WRONLY | os.O_NONBLOCK | os.O_NOFOLLOW
    fd = os.open(CHANNEL / name, flags)
    try:
        # Fixed-size pwrite avoids a visible truncate/rewrite gap.
        if not stat.S_ISREG(os.fstat(fd).st_mode) or os.pwrite(fd, payload, 0) != len(payload):
            raise OSError("status channel unavailable")
    finally:
        os.close(fd)


def job_started(env):
    def number(key, bits):
        value = env.get("GITHUB_" + key, "")
        if value.isascii() and value.isdecimal() and len(value) <= 20:
            parsed = int(value)
            if parsed < (1 << bits):
                return parsed
        return 0

    fields = ("REPOSITORY", "JOB", "WORKFLOW", "REF", "SHA")
    values = (env.get("GITHUB_" + key, "")[:256].encode("utf-8", "replace") for key in fields)
    report("job", JOB_RECORD.pack(number("RUN_ID", 64), number("RUN_ATTEMPT", 32), *values))


def check_environment(uid):
    if (os.getpid() != 1 or uid != os.getuid() or uid != os.getgid()
            or set(os.getgroups()) - {uid} or uid == 0):
        raise RuntimeError("identity")
    if not os.statvfs("/").f_flag & os.ST_RDONLY or not os.access(LISTENER, os.X_OK):
        raise RuntimeError("image")
    for path in ("/run/dbus/system_bus_socket", "/run/systemd/private", "/run/runfob",
                 "/var/run/docker.sock", "/dev/mem", "/dev/kvm", "/dev/sda"):
        if os.path.exists(path):
            raise RuntimeError("unexpected host resource")
    for path in (RUNNER, "/tmp", "/home/runner", "/work", "/var/tmp"):
        if not os.access(path, os.W_OK | os.X_OK):
            raise RuntimeError("workspace")


def check_network():
    # Use the same DNS, routing policy and CA bundle as the job. No token.
    context = ssl.create_default_context()
    with socket.create_connection(("api.github.com", 443), timeout=6) as stream, \
            context.wrap_socket(stream, server_hostname="api.github.com"):
        pass


def receive():
    fd = os.open(CHANNEL / "jit", os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    try:
        if not stat.S_ISFIFO(os.fstat(fd).st_mode):
            raise OSError("invalid channel")
        poll = select.poll()
        poll.register(fd, select.POLLIN)
        report("state", b"W")
        end = time.monotonic() + 300
        payload = bytearray()
        while time.monotonic() < end:
            if not poll.poll(1000):
                continue
            block = os.read(fd, 16384)
            if not block:
                raise EOFError("incomplete registration")
            payload.extend(block)
            if payload.endswith(b"\n") and len(payload) <= MAX_JIT + 1:
                payload.pop()
                break
            if len(payload) > MAX_JIT:
                raise ValueError("registration too large")
        else:
            raise TimeoutError("registration timeout")
        if not payload:
            raise ValueError("missing registration")
        base64.b64decode(payload, validate=True)
        return payload.decode("ascii")
    finally:
        os.close(fd)


def launch():
    # Do not place the registration in PID 1's environment, argv or a file.
    env = dict(ENV, ACTIONS_RUNNER_INPUT_JITCONFIG=receive())
    try:
        process = subprocess.Popen(
            [str(LISTENER), "run"], cwd=RUNNER, env=env, stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE, stderr=subprocess.STDOUT, close_fds=True,
        )
    finally:
        env.clear()
    report("state", b"H")
    return process


def monitor(listener):
    # Poll the listener output for two stable runner messages only. Never retain
    # a log line. Reap adopted orphan processes even when the pipe is idle.
    pipe = listener.stdout.fileno()
    poll = select.poll()
    poll.register(pipe, select.POLLIN)
    tail = b""
    busy = False
    while True:
        if poll.poll(200):
            block = os.read(pipe, 16384)
            if not block:
                poll.unregister(pipe)
            elif not busy:
                text = tail + block
                if b"Running job:" in text:
                    report("state", b"B")
                    busy = True
                elif b"Listening for Jobs" in text:
                    report("state", b"L")
                tail = text[-18:]
        while True:
            pid, status = os.waitpid(-1, os.WNOHANG)
            if not pid:
                break
            if pid == listener.pid:
                listener.returncode = os.waitstatus_to_exitcode(status)
                listener.stdout.close()
                return listener.returncode


def init(uid):
    os.umask(0o077)
    # PID 1 must install a handler to receive SIGTERM. A deliberate drain is
    # a normal service stop. Only the listener can produce a finished report.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    try:
        check_environment(uid)
    except (OSError, RuntimeError):
        report("state", b"I")
        return 1
    try:
        check_network()
    except (OSError, ValueError):
        report("state", b"N")
        return 1
    try:
        result = monitor(launch())
    except (OSError, ValueError, EOFError):
        result = 1
    report("state", b"D" if result == 0 else b"F")
    return 0 if result == 0 else 1


def main(args):
    if args == ["job"]:
        # An unavailable telemetry channel must not fail the user's workflow.
        try:
            job_started(os.environ)
        except (OSError, ValueError):
            return 0
        return 0
    if len(args) == 2 and args[0] == "init":
        return init(int(args[1]))
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
