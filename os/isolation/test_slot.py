"""Non-privileged tests. Run offline-smoke separately in a throwaway Linux VM."""
import base64
import contextlib
import importlib.machinery
import importlib.util
import io
import json
import os
import runpy
import socket
import stat
import struct
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock, call, patch


def load(name, filename):
    loader = importlib.machinery.SourceFileLoader(name, str(Path(__file__).with_name(filename)))
    spec = importlib.util.spec_from_loader(name, loader)
    result = importlib.util.module_from_spec(spec)
    sys.modules[name] = result
    loader.exec_module(result)
    return result


host = load("runfob_slot", "runfob-slot")
worker = load("runfob_worker", "worker.py")
fixture = load("runfob_fixture", "offline-smoke")


class SlotTests(unittest.TestCase):
    def setUp(self):
        self.slot = host.Slot(1)

    def test_strict_slot_numbers(self):
        for number in range(1, 17):
            action, slot = host.parse_args(["prepare", str(number)])
            self.assertEqual((action, slot.uid), ("prepare", 61000 + number))
            self.assertEqual(slot.link, "rfs" + str(number))
        for bad in ("", "0", "00", "01", " 1", "17", "-1", "1\n", "²", "٣", "1;id", "../1"):
            with self.subTest(bad=bad), self.assertRaises(host.Failure):
                host.parse_args(["launch", bad])
        for bad in ([], ["status"], ["unknown", "1"], ["launch", "1", "SECRET"]):
            with self.subTest(bad=bad), self.assertRaises(host.Failure):
                host.parse_args(bad)

    def test_distinct_identities_and_subnets(self):
        slots = [host.Slot(n) for n in range(1, 17)]
        self.assertEqual(len({s.user for s in slots}), 16)
        self.assertEqual(len({s.unit for s in slots}), 16)
        self.assertEqual(len({s.subnet for s in slots}), 16)
        for slot in slots:
            self.assertEqual(slot.subnet.prefixlen, 30)
            self.assertTrue(any(slot.subnet.subnet_of(net) for net in host.DENY))

    def test_batch_poll_uses_one_query_and_preserves_input_order(self):
        action, slots = host.parse_args(["poll", "4", "1", "5"])
        self.assertEqual(action, "poll")
        for bad in ([], ["0"], ["1", "1"], ["17"], ["1", "1 "], ["1"] * 17):
            with self.subTest(bad=bad), self.assertRaises(host.Failure):
                host.parse_args(["poll", *bad])
        output = "\n\n".join(f"Id={slot.unit}\nLoadState=loaded\nMainPID={slot.number}"
                             for slot in reversed(slots))

        def fake_status(slot, info):
            self.assertEqual(info["MainPID"], str(slot.number))
            if slot.number == 4:
                raise host.Failure("malformed slot file")
            return {"state": "busy", "job": None}

        with tempfile.TemporaryDirectory() as tmp, patch.object(host, "SLOTS", Path(tmp)), \
                patch.object(host, "command", return_value=output.encode()) as query, \
                patch.object(host, "status", side_effect=fake_status):
            data = host.poll(slots)
            query.assert_called_once()
            self.assertEqual(list(data.keys()), ["4", "1", "5"])
            self.assertEqual([item["state"] for item in data.values()], ["failed", "busy", "busy"])

    def test_batch_size_fits_supervisor_limit_with_hostile_metadata(self):
        # Invalid UTF-8 produces one ASCII-escaped replacement per byte.
        job = host.job_metadata(b"\xff" * host.JOB_RECORD.size)
        counters = {name: 2**64 - 1 for name in
                    ("cpu_usec", "memory_bytes", "scratch_bytes", "rx_bytes", "tx_bytes")}
        record = {"state": "busy", "job": job, **counters}
        batch = {str(n): record for n in range(1, host.MAX_WORKERS + 1)}
        self.assertLess(len(json.dumps(batch).encode()), 128 * 1024)

    def test_registration_size_and_encoding(self):
        for data in (b"e30=", b"e30=\n", b"a" * host.MAX_JIT):
            self.assertEqual(host.registration(io.BytesIO(data)), data.rstrip(b"\n"))
        for bad in (b"", b"\n", b"e30=\n\n", b"a" * (host.MAX_JIT + 4), b"SECRETx!", b"{}"):
            with self.subTest(length=len(bad)), self.assertRaises(host.Failure) as raised:
                host.registration(io.BytesIO(bad))
            self.assertNotIn("SECRET", str(raised.exception))

    def test_untrusted_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            directory = Path(tmp)
            target = directory / "file"
            target.write_bytes(b"012345")
            self.assertEqual(host.read(target, 6), b"012345")
            with self.assertRaises(host.Failure):
                host.read(target, 5)
            symlink = directory / "link"
            symlink.symlink_to(target)
            with self.assertRaises(OSError):
                host.read(symlink)
            fifo = directory / "pipe"
            os.mkfifo(fifo)
            with self.assertRaises(host.Failure):
                host.read(fifo)
            with self.assertRaises(host.Failure):
                host.read(directory)

    def test_command_diagnostics_hide_output(self):
        with patch.object(host.subprocess, "run", return_value=Mock(returncode=1, stdout=b"SECRET")):
            with self.assertRaises(host.Failure) as raised:
                host.command("nft", "-f", "-", data=b"SECRET")
            self.assertNotIn("SECRET", str(raised.exception))
        with patch.object(host.subprocess, "run", return_value=Mock(returncode=0, stdout=b"ok")) as execute:
            self.assertEqual(host.command("ip", "addr"), b"ok")
            self.assertEqual(execute.call_args.kwargs["env"], host.SAFE_ENV)
            self.assertIs(execute.call_args.kwargs["stdin"], subprocess.DEVNULL)

    def test_mountinfo_exact_paths(self):
        with patch.object(host, "read", return_value=b"15 10 0:42 / /target rw - tmpfs tmpfs rw\n"):
            self.assertTrue(host.mounted("/target"))
            self.assertFalse(host.mounted("/target/other"))
            self.assertFalse(host.mounted("/targ"))

    def test_service_has_no_registration_or_host_mounts(self):
        args = host.service_command(self.slot)
        self.assertEqual(args[-5:], ["/usr/bin/python3", "-IB", "/opt/runfob/worker.py", "init", "61001"])
        properties = dict(arg[11:].split("=", 1) for arg in args if arg.startswith("--property="))
        for name in ("PrivatePIDs", "PrivateUsers", "PrivateDevices", "PrivateMounts", "PrivateIPC",
                     "NoNewPrivileges", "RestrictNamespaces", "ProtectControlGroups"):
            self.assertEqual(properties[name], "yes")
        self.assertEqual(properties["User"], "runfob1")
        self.assertEqual(properties["MemoryMax"], "4G")
        self.assertEqual(properties["MemorySwapMax"], "0")
        self.assertEqual(properties["TasksMax"], "1024")
        self.assertEqual(properties["CPUQuota"], "200%")
        self.assertEqual(properties["LimitCORE"], "0")
        self.assertEqual(properties["BindLogSockets"], "no")
        self.assertEqual(properties["CapabilityBoundingSet"], "")
        self.assertEqual(properties["NetworkNamespacePath"], "/run/netns/rfs1")
        self.assertEqual(properties["KillMode"], "control-group")
        for value in ("ACTIONS_RUNNER_INPUT", "docker.sock", "host.sock", "Environment=", "/root:"):
            self.assertNotIn(value, " ".join(args))
        for path in properties["BindPaths"].split() + properties["BindReadOnlyPaths"].split():
            self.assertTrue(path.startswith("/run/runfob/slots/1/"))

    def test_initialization_order_and_rollback(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
            stack.enter_context(patch.object(host, "SLOTS", Path(tmp)))
            stack.enter_context(patch.object(host, "service", return_value={"LoadState": "not-found"}))
            stack.enter_context(patch.object(host, "CGROUP", Path(tmp)))
            calls = Mock()
            for name in ("filesystem", "network", "command", "ready", "cleanup"):
                stub = stack.enter_context(patch.object(host, name))
                calls.attach_mock(stub, name)
            calls.ready.side_effect = host.Failure("test")
            with self.assertRaises(host.Failure):
                host.prepare(self.slot)
            self.assertEqual([item[0] for item in calls.mock_calls],
                             ["filesystem", "network", "command", "ready", "cleanup"])
            # Retained reservations cannot be silently reused.
            with self.assertRaises(host.Failure):
                host.prepare(self.slot)
            calls.cleanup.assert_called_once()

    def test_one_shot_registration(self):
        with tempfile.TemporaryDirectory() as tmp, contextlib.ExitStack() as stack:
            stack.enter_context(patch.object(host, "SLOTS", Path(tmp)))
            self.slot.path.mkdir()
            stack.enter_context(patch.object(host, "trusted_dir"))
            stack.enter_context(patch.object(host, "check_isolation", return_value=432))
            stack.enter_context(patch.object(host, "read", return_value=b"432"))
            stack.enter_context(patch.object(host, "signal_state", side_effect=[b"W", b"H"]))
            stack.enter_context(patch.object(host.sys, "stdin", Mock(buffer=io.BytesIO(b"e30="))))
            stack.enter_context(patch.object(host, "create", side_effect=lambda path, _: path.touch()))
            send = stack.enter_context(patch.object(host, "write_jit"))
            host.launch(self.slot)
            with self.assertRaises(host.Failure):
                host.launch(self.slot)
            send.assert_called_once_with(self.slot.io / "jit", b"e30=")

    def test_changed_pid_never_receives_jit(self):
        with patch.object(host, "trusted_dir"), patch.object(host, "read", return_value=b"1"), \
                patch.object(host, "signal_state", return_value=b"W"), \
                patch.object(host, "check_isolation", return_value=2), \
                patch.object(host, "write_jit") as send:
            with self.assertRaises(host.Failure):
                host.launch(self.slot)
            send.assert_not_called()

    def test_resource_limits_must_be_effective(self):
        vals = {"cpu.max": b"200000 100000", "memory.max": b"4294967296",
                "memory.high": b"3758096384", "memory.swap.max": b"0", "pids.max": b"1024"}
        scratch = Mock(f_blocks=2**19, f_frsize=4096, f_files=131072)
        with patch.object(host, "read", side_effect=lambda path: vals[path.name]), \
                patch.object(host.os, "statvfs", return_value=scratch):
            host.check_limits(self.slot)
            for name in vals:
                bad = b"300000 100000" if name == "cpu.max" else b"1"
                with self.subTest(name=name), patch.dict(vals, {name: bad}), self.assertRaises(host.Failure):
                    host.check_limits(self.slot)
            scratch.f_blocks += 1
            with self.assertRaises(host.Failure):
                host.check_limits(self.slot)

    def test_empty_cleanup_idempotent_and_leftovers_rejected(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(host, "SLOTS", Path(tmp)), \
                patch.object(host, "NETDEV", Path(tmp)), patch.object(host, "NETNS", Path(tmp)), \
                patch.object(host, "CGROUP", Path(tmp)), patch.object(host, "command") as command:
            host.cleanup(self.slot)
            host.cleanup(self.slot)
            command.assert_not_called()
            (Path(tmp) / self.slot.link).mkdir()
            with self.assertRaises(host.Failure):
                host.cleanup(self.slot)

    def test_cleanup_never_recurses_into_unexpected_entries(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(host, "SLOTS", Path(tmp)), \
                patch.object(host, "trusted_dir"), patch.object(host, "stop"), \
                patch.object(host, "mounted", return_value=False), patch.object(host, "remove_network"):
            self.slot.path.mkdir()
            self.slot.scratch.mkdir()
            sentinel = self.slot.scratch / "unexpected"
            sentinel.write_bytes(b"keep")
            with self.assertRaises(OSError):
                host.cleanup(self.slot)
            self.assertEqual(sentinel.read_bytes(), b"keep")

    def test_status_uses_service_exit_and_not_just_reported_phase(self):
        empty = bytes(host.JOB_RECORD.size)
        with tempfile.TemporaryDirectory() as tmp, patch.object(host, "SLOTS", Path(tmp)), \
                patch.object(host, "trusted_dir"), patch.object(host, "service") as service, \
                patch.object(host, "signal_state") as state, patch.object(host, "read", return_value=empty), \
                patch.object(host, "counters", return_value={"rx_bytes": 17}):
            self.assertEqual(host.status(self.slot), {"state": "failed", "job": None})
            self.slot.path.mkdir()
            service.return_value = {"SubState": "running"}
            for code, phase in ((b"W", "waiting"), (b"H", "waiting"), (b"L", "listening"),
                                (b"B", "busy"), (b"F", "failed"), (b"D", "waiting"), (b"?", "failed")):
                state.return_value = code
                self.assertEqual(host.status(self.slot), {"state": phase, "job": None, "rx_bytes": 17})
            state.return_value = b"D"
            service.return_value = {"SubState": "failed", "Result": "oom-kill"}
            self.assertEqual(host.status(self.slot)["state"], "failed")
            service.return_value = {"SubState": "exited", "Result": "success", "ExecMainStatus": "0"}
            self.assertEqual(host.status(self.slot)["state"], "finished")

    def test_counter_directions_and_scratch(self):
        values = {"cpu.stat": b"usage_usec 123\nuser_usec 10\n", "memory.current": b"456",
                  "tx_bytes": b"15", "rx_bytes": b"7"}
        with patch.object(host, "read", side_effect=lambda path: values[path.name]), \
                patch.object(host, "mounted", return_value=True), \
                patch.object(host.os, "statvfs", return_value=Mock(f_blocks=7, f_bfree=5, f_frsize=4)):
            self.assertEqual(host.counters(self.slot), {
                "cpu_usec": 123, "memory_bytes": 456, "rx_bytes": 15, "tx_bytes": 7, "scratch_bytes": 8})


class NetworkTests(unittest.TestCase):
    def test_dns_only_usable_servers(self):
        data = b"""# network-generated
nameserver 127.0.0.53
nameserver ::1
nameserver 169.254.169.254
nameserver 198.19.254.4
nameserver x;rm
nameserver 10.77.79.1
nameserver 10.77.79.1
nameserver 8.8.8.8 # secondary
nameserver 1.1.1.1
nameserver 9.9.9.9
"""
        self.assertEqual(list(map(str, host.resolver_ips(data))), ["10.77.79.1", "8.8.8.8", "1.1.1.1"])

    def test_route_validates_uplink_and_collision(self):
        def routes(dev, dst):
            return [json.dumps([{"gateway": "10.0.2.2", "dev": dev}]), json.dumps([{"dst": dst}])]
        with patch.object(host, "command", side_effect=routes("eth0", "142.1.0.0/16")):
            dev, gateway, blocked = host.route(host.Slot(2))
            self.assertEqual(dev, "eth0")
            self.assertIn("142.1.0.0/16", blocked)
            self.assertEqual(str(gateway), "10.0.2.2")
        for dev, subnet in (('eth0";bad', "10.0.0.0/8"), ("rfs1", "10.0.0.0/8"),
                            ("eth0", "198.19.254.0/24")):
            with patch.object(host, "command", side_effect=routes(dev, subnet)), self.assertRaises(host.Failure):
                host.route(host.Slot(1))

    def test_policy_defaults_and_egress_order(self):
        rules = host.network_rules(host.Slot(1), "eth0", "192.168.10.1", "10.0.0.0/8", ["10.0.0.1"])
        script = host.firewall([rules]).decode()
        self.assertIn("policy drop", script)
        self.assertIn('iifname "rfs*" drop', script)
        self.assertIn('oifname "rfs*" drop', script)
        self.assertIn("ct state established,related accept", script)
        self.assertIn("rt ip nexthop 192.168.10.1 tcp dport 443", script)
        self.assertLess(script.index("udp dport 53"), script.index("10.0.0.0/8"))
        self.assertLess(script.index("10.0.0.0/8"), script.index("tcp dport 443"))
        self.assertNotIn("tcp dport 80", script)
        self.assertNotIn("ip6 saddr", script)

    def test_fixture_dns(self):
        prefix = struct.pack("!6H", 1212, 256, 1, 0, 0, 0) + b"\x03api\x06github\x03com\x00"
        response = fixture.answer(prefix + b"\x00\x01\x00\x01")
        self.assertEqual(response[-4:], socket.inet_aton(fixture.ADDRESS))
        self.assertEqual(fixture.answer(prefix + b"\x00\x1c\x00\x01")[6:8], b"\0\0")
        self.assertIsNone(fixture.answer(b"not DNS"))


class WorkerTests(unittest.TestCase):
    def test_hook_to_core_round_trip(self):
        env = {"GITHUB_REPOSITORY": "sample/project", "GITHUB_RUN_ID": "42", "GITHUB_RUN_ATTEMPT": "3",
                   "GITHUB_SHA": "a" * 40, "GITHUB_REF": "refs/heads/main", "GITHUB_JOB": "linux",
                   "GITHUB_WORKFLOW": "check\n\x1b[31m\u202edemo", "GITHUB_TOKEN": "not-for-display"}
        with patch.object(worker, "report") as report:
            worker.job_started(env)
        name, data = report.call_args.args
        self.assertEqual(name, "job")
        self.assertEqual(len(data), host.JOB_RECORD.size)
        self.assertNotIn(b"not-for-display", data)
        job = host.job_metadata(data)
        self.assertEqual(job["name"], "linux")
        self.assertEqual(job["repo"], "sample/project")
        self.assertEqual(job["run_id"], 42)
        self.assertEqual(job["attempt"], 3)
        self.assertEqual(job["job_id"], 0)
        self.assertEqual(job["commit"], "a" * 40)
        self.assertTrue(job["workflow"].isprintable())
        self.assertEqual(job["git_ref"], "refs/heads/main")

    def test_job_record_rejects_malformed_values(self):
        self.assertIsNone(host.job_metadata(b""))
        self.assertIsNone(host.job_metadata(bytes(host.JOB_RECORD.size)))
        self.assertIsNone(host.job_metadata(bytes(host.JOB_RECORD.size + 1)))
        with patch.object(worker, "report") as report:
            worker.job_started({"GITHUB_RUN_ID": "9" * 9000, "GITHUB_RUN_ATTEMPT": "-4",
                                "GITHUB_REPOSITORY": "host/../../etc", "GITHUB_JOB": "🏃" * 10000,
                                "GITHUB_SHA": "z" * 64})
        job = host.job_metadata(report.call_args.args[1])
        self.assertEqual((job["repo"], job["commit"], job["run_id"], job["attempt"]), ("", "", 0, 0))
        self.assertLessEqual(len(job["name"]), 128)

    def test_fifo_handoff_and_no_argv_secrets(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(worker, "CHANNEL", Path(tmp)), \
                patch.object(worker, "MAX_JIT", host.MAX_JIT):
            fifo = Path(tmp) / "jit"
            os.mkfifo(fifo, 0o600)
            ready = threading.Event()
            output = []

            def receive():
                output.append(worker.receive())
            with patch.object(worker, "report", side_effect=lambda *_: ready.set()):
                thread = threading.Thread(target=receive, daemon=True)
                thread.start()
                self.assertTrue(ready.wait(3))
                data = base64.b64encode(b"X" * 1200)
                with fifo.open("wb") as stream:
                    stream.write(data + b"\n")
                thread.join(5)
                self.assertEqual(len(output), 1)
                self.assertEqual(output, [data.decode("ascii")])

        captured = {}

        def capture(args, **kwargs):
            captured.update(args=args, env=dict(kwargs["env"]))
            return 0
        with patch.object(worker, "receive", return_value="SECRET"), \
                patch.object(worker, "report"), patch.object(worker.subprocess, "Popen", side_effect=capture):
            worker.launch()
        self.assertEqual(captured["args"], ["/opt/actions-runner/bin/Runner.Listener", "run"])
        self.assertEqual(captured["env"]["ACTIONS_RUNNER_INPUT_JITCONFIG"], "SECRET")
        self.assertNotIn("ACTIONS_RUNNER_INPUT_JITCONFIG", worker.ENV)

    def test_monitor_ignores_noise_and_reports_listener_states(self):
        code = ("import sys,time; print('Listening for Jobs',flush=True);time.sleep(.12);"
                "print('x'*120000);print('Running job: test',flush=True);time.sleep(.12);sys.exit(9)")
        process = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE)
        with patch.object(worker, "report") as report:
            self.assertEqual(worker.monitor(process), 9)
        self.assertIn(call("state", b"L"), report.call_args_list)
        self.assertEqual(report.call_args, call("state", b"B"))

    def test_preflight_failure_stops_before_registration(self):
        for target, code in (("check_environment", b"I"), ("check_network", b"N")):
            with patch.object(worker.signal, "signal"), patch.object(worker.os, "umask"), \
                    patch.object(worker, "check_environment"), patch.object(worker, "launch") as launch, \
                    patch.object(worker, "report") as report, patch.object(worker, target, side_effect=OSError):
                self.assertEqual(worker.init(61001), 1)
                launch.assert_not_called()
                report.assert_called_once_with("state", code)


class HostFixture(unittest.TestCase):
    """Use real temporary directories, fake mount commands and a fake procfs.

    No fixture command can reach systemctl, mount, ip, nft or a real cgroup.
    """
    def setUp(self):
        stack = contextlib.ExitStack()
        self.addCleanup(stack.close)
        self.root = Path(stack.enter_context(tempfile.TemporaryDirectory()))
        for name in ("SLOTS", "BUNDLES", "NETDEV", "NETNS", "CGROUP", "PROC", "FORWARD"):
            path = self.root / name
            if name != "FORWARD":
                path.mkdir()
            stack.enter_context(patch.object(host, name, path))
        host.FORWARD.write_bytes(b"0\n")
        self.slot = host.Slot(1)
        self.slot.path.mkdir()
        self.commands = []

        def command(*args, **kwargs):
            self.commands.append((args, kwargs))
            if args[:2] == ("ip", "link"):
                if args[2] == "add":
                    (host.NETDEV / args[3]).touch()
                if args[2] == "delete":
                    (host.NETDEV / args[3]).unlink()
            if args[:2] == ("ip", "netns"):
                if args[2] == "add":
                    (host.NETNS / args[3]).touch()
                if args[2] == "delete":
                    (host.NETNS / args[3]).unlink()
            return b""

        # Model root ownership on temporary files without changing file owners.
        fstat = os.fstat

        def root_info(fd):
            info = fstat(fd)
            return Mock(st_mode=info.st_mode, st_uid=0)

        self.command = stack.enter_context(patch.object(host, "command", side_effect=command))
        stack.enter_context(patch.object(os, "fstat", side_effect=root_info))
        stack.enter_context(patch.object(os, "chown"))
        stack.enter_context(patch.object(os, "fchown"))

    def test_control_file_access(self):
        path = self.root / "private"
        host.create(path, b"private")
        self.assertEqual(host.read(path, private=True), b"private")
        with self.assertRaises(FileExistsError):
            host.create(path, b"cannot overwrite")
        path.chmod(0o666)
        with self.assertRaises(host.Failure):
            host.read(path, private=True)
        with self.assertRaises(host.Failure):
            host.trusted_dir(path)

    def test_bundle_layers_and_runner_workspace(self):
        for count in (1, 4):
            slot = host.Slot(count + 1)
            slot.path.mkdir()
            for pack in host.PACK_ORDER[-count:]:
                (host.BUNDLES / pack).mkdir(exist_ok=True)
            with patch.object(host, "mounted", return_value=True), patch.object(host, "trusted_dir"), \
                    patch.object(os, "statvfs", return_value=Mock(f_flag=os.ST_RDONLY)), \
                    patch.object(host, "read", return_value=b"root:x:0:0:root:/root:/bin/sh\n"):
                host.filesystem(slot)
            self.assertTrue(stat.S_ISFIFO((slot.io / "jit").lstat().st_mode))
            self.assertEqual((slot.io / "jit").stat().st_mode & 0o777, 0o640)
            self.assertEqual((slot.io / "state").stat().st_mode & 0o777, 0o620)
            self.assertEqual((slot.io / "worker.py").stat().st_mode & 0o777, 0o444)
            self.assertEqual((slot.io / "job").stat().st_size, worker.JOB_RECORD.size)
            self.assertIn(f"runner:x:{slot.uid}", (slot.io / "passwd").read_text())
            self.assertTrue((slot.scratch / "upper").is_dir())
            calls = [" ".join(map(str, args)) for args, _ in self.commands]
            self.assertTrue(any("size=2G,nr_inodes=131072" in line for line in calls))
            if count > 1:
                lowers = ":".join(str(host.BUNDLES / name) for name in host.PACK_ORDER[-count:])
                self.assertTrue(any("lowerdir=" + lowers in line for line in calls))
            else:
                self.assertTrue(any("--bind" in line for line in calls))

    def test_bundle_rejects_writable_or_missing_mount(self):
        with patch.object(host, "trusted_dir"), patch.object(host, "mounted", return_value=False), \
                self.assertRaises(host.Failure):
            host.verify_bundle(self.root)

    def test_network_lifecycle_across_two_slots(self):
        slots = [self.slot, host.Slot(2)]
        slots[1].path.mkdir()
        for slot in slots:
            slot.io.mkdir()
            with patch.object(host, "route", return_value=("uplink", "10.0.2.2", "10.0.0.0/8")), \
                    patch.object(host, "dns", return_value=["10.0.2.3"]):
                host.network(slot)
            self.assertIn("nameserver 10.0.2.3", (slot.io / "resolv.conf").read_text())
        self.assertEqual(host.FORWARD.read_bytes(), b"1\n")
        calls = [args for args, _ in self.commands]
        install = calls.index(("nft", "-f", "-"))
        self.assertLess(install, calls.index(("ip", "link", "set", "rfs1", "up")))
        policies = [kwargs["data"] for _, kwargs in self.commands if "data" in kwargs]
        self.assertIn(b"rfs1", policies[-1])
        self.assertIn(b"rfs2", policies[-1])
        host.remove_network(self.slot)
        self.assertEqual(host.FORWARD.read_bytes(), b"1\n")
        host.remove_network(slots[1])
        host.remove_network(slots[1])
        self.assertEqual(host.FORWARD.read_bytes(), b"0\n")
        self.assertFalse((host.SLOTS / ".forward").exists())
        self.assertFalse(any(host.NETDEV.iterdir()))
        self.assertFalse(any(host.NETNS.iterdir()))
        host.apply_firewall()

    def test_dns_lookup_falls_back_and_refuses_unsafe_resolver(self):
        with patch.object(os.path, "lexists", side_effect=[False, True, True]), \
                patch.object(os.path, "islink", return_value=False), \
                patch.object(host, "read", side_effect=[b"nameserver 127.0.0.53", b"nameserver 10.0.2.3"]):
            self.assertEqual(host.dns(), [host.IP("10.0.2.3")])
        with patch.object(os.path, "lexists", return_value=False), self.assertRaises(host.Failure):
            host.dns()
        self.assertEqual(host.resolver_ips(b"nameserver \xff\n"), [])

    def test_effective_namespace_checks(self):
        proc = host.PROC / "456"
        status = (b"Name:\tpython3\nUid:\t61001 61001 61001 61001\nGid:\t61001 61001 61001 61001\n"
                  b"NoNewPrivs: 1\nNSpid: 456 1\nCapPrm: 0\nCapEff: 0\nCapBnd: 0\n")
        (proc / "ns").mkdir(parents=True)
        (proc / "status").write_bytes(status)
        (host.PROC / "1/ns").mkdir(parents=True)
        (host.NETNS / self.slot.link).touch()
        for ns in ("mnt", "pid", "user", "ipc", "net"):
            (host.PROC / "1/ns" / ns).symlink_to(self.root)
            (proc / "ns" / ns).symlink_to(host.NETNS / self.slot.link)
        self.slot.cgroup.mkdir()
        (self.slot.cgroup / "cgroup.procs").write_bytes(b"456\n")
        host.FORWARD.write_bytes(b"1\n")
        self.command.side_effect = None
        self.command.return_value = b"Id=runfob-slot-1.service\nLoadState=loaded\nMainPID=456\nSubState=running\n"
        with patch.object(host, "check_limits"):
            self.assertEqual(host.check_isolation(self.slot), 456)
            for before, after in ((b"61001", b"0"), (b"NoNewPrivs: 1", b"NoNewPrivs: 0"),
                                  (b"CapBnd: 0", b"CapBnd: 1"), (b"NSpid: 456 1", b"NSpid: 456 2")):
                (proc / "status").write_bytes(status.replace(before, after))
                with self.assertRaises(host.Failure):
                    host.check_isolation(self.slot)
            (proc / "status").write_bytes(status)
            (proc / "ns/net").unlink()
            (proc / "ns/net").symlink_to(self.root)
            with self.assertRaises(host.Failure):
                host.check_isolation(self.slot)

    def test_ready_waits_for_verified_service(self):
        self.slot.cgroup.mkdir()
        (self.slot.cgroup / "cgroup.events").touch()
        self.slot.io.mkdir()
        (self.slot.io / "state").write_bytes(b"W")
        with patch.object(host, "check_isolation", return_value=456):
            host.ready(self.slot)
        self.assertEqual((self.slot.path / "prepared").read_bytes(), b"456")
        for code in (b"N", b"I", b"F"):
            (self.slot.io / "state").write_bytes(code)
            with self.assertRaises(host.Failure):
                host.ready(self.slot)
        (self.slot.io / "state").write_bytes(b"-")
        with patch.object(host.time, "monotonic", side_effect=[0, 0, 26]), \
                patch.object(host.time, "sleep"), self.assertRaises(host.Failure):
            host.ready(self.slot)

    def test_failed_registration_is_never_reusable(self):
        # Match ready()'s private control file even with a group-writable umask.
        host.create(self.slot.path / "prepared", b"44")
        with patch.object(host, "trusted_dir"), patch.object(host, "check_isolation", return_value=44), \
                patch.object(host, "signal_state", return_value=b"W"), \
                patch.object(host, "write_jit"), patch.object(host.time, "sleep"), \
                patch.object(host.sys, "stdin", Mock(buffer=io.BytesIO(b"e30="))), \
                patch.object(host.time, "monotonic", side_effect=[0, 0, 6]), \
                self.assertRaisesRegex(host.Failure, "worker handoff timeout"):
            host.launch(self.slot)
        self.assertTrue((self.slot.path / "consumed").exists())

    def test_fifo_writes_explicit_frame(self):
        fifo = self.root / "pipe"
        os.mkfifo(fifo, 0o600)
        fd = os.open(fifo, os.O_RDONLY | os.O_NONBLOCK)
        try:
            with patch.object(host.select, "poll") as poll:
                poll.return_value.poll.side_effect = [[], [(fd, host.select.POLLOUT)]]
                host.write_jit(fifo, b"e30=")
            self.assertEqual(os.read(fd, 100), b"e30=\n")
        finally:
            os.close(fd)

    def test_partial_cleanup_with_missing_links(self):
        (self.slot.path / "network").touch()
        host.remove_network(self.slot)
        self.assertFalse((self.slot.path / "network").exists())
        with patch.object(host, "service", side_effect=[
                {"LoadState": "loaded"}, {"ActiveState": "inactive"},
                {"LoadState": "loaded", "ActiveState": "inactive"}]):
            host.stop(self.slot)
        self.command.assert_called_once_with("systemctl", "stop", self.slot.unit, allowed=(0, 5))

    def test_metadata_marks_listener_busy_before_stdout_arrives(self):
        self.slot.io.mkdir()
        (self.slot.io / "state").write_bytes(b"L")
        (self.slot.io / "job").write_bytes(host.JOB_RECORD.pack(
            1, 2, b"sample/project", b"key", b"name", b"ref", b""))
        with patch.object(host, "trusted_dir"), patch.object(host, "mounted", return_value=False):
            data = host.status(self.slot, {"SubState": "running"})
        self.assertEqual(data["state"], "busy")
        self.assertNotIn("scratch_bytes", data)

    def test_cgroup_cleanup_resets_failure_and_removes_descendants(self):
        self.slot.cgroup.mkdir()
        (self.slot.cgroup / "cgroup.events").write_bytes(b"populated 1\n")
        self.assertTrue(host.populated(self.slot))
        kill = self.slot.cgroup / "cgroup.kill"
        kill.touch()
        with patch.object(host, "service", side_effect=[
                {"LoadState": "loaded"}, {"ActiveState": "failed"}, {"LoadState": "not-found"}]), \
                patch.object(host, "populated", side_effect=[True, True, False, False]), \
                patch.object(host.time, "sleep"):
            host.stop(self.slot)
        self.assertEqual(kill.read_bytes(), b"1\n")
        self.command.assert_any_call("systemctl", "reset-failed", self.slot.unit)

    def test_cleanup_unmounts_runner_before_scratch(self):
        paths = [self.slot.path / "runner", self.slot.scratch, self.slot.path / "root", self.slot.io]
        for path in paths:
            path.mkdir()
        with patch.object(host, "service", return_value={"LoadState": "not-found"}), \
                patch.object(host, "trusted_dir"), patch.object(host, "mounted", side_effect=[True, False] * 4):
            host.cleanup(self.slot)
        self.assertEqual(self.command.call_args_list, [call("umount", "--", path) for path in paths])
        self.assertFalse(self.slot.path.exists())

    def test_cli_batch_and_errors(self):
        printed, errors = io.StringIO(), io.StringIO()
        with patch.object(host.sys, "platform", "linux"), patch.object(host.os, "geteuid", return_value=0), \
                patch.object(host.os, "umask"), patch.object(host.resource, "setrlimit"), \
                patch.object(host, "trusted_dir"), patch.object(host, "prepare") as create, \
                patch.object(host, "status", return_value={"state": "waiting"}), \
                patch.object(host, "poll", return_value={"1": {"state": "waiting"}}), \
                contextlib.redirect_stdout(printed), contextlib.redirect_stderr(errors):
            for args in (["prepare", "1"], ["status", "1"], ["poll", "1"]):
                self.assertEqual(host.cli(args), 0)
            create.assert_called_once_with(self.slot)
            create.side_effect = OSError("SECRET")
            self.assertEqual(host.cli(["prepare", "1"]), 1)
            self.assertEqual(host.cli(["prepare", "bad"]), 1)
        self.assertNotIn("SECRET", errors.getvalue())
        one, batch = map(json.loads, printed.getvalue().splitlines())
        self.assertEqual(one, batch["1"])

    def test_entry_points_reject_bad_command_before_side_effects(self):
        for path, code in ((host.__file__, 1), (worker.__file__, 2)):
            with patch.object(sys, "argv", [path, "invalid"]), contextlib.redirect_stderr(io.StringIO()), \
                    self.assertRaises(SystemExit) as exc:
                runpy.run_path(path, run_name="__main__")
            self.assertEqual(exc.exception.code, code)


class WorkerChecks(unittest.TestCase):
    def test_environment_fails_closed(self):
        with contextlib.ExitStack() as stack:
            for name in ("getuid", "getgid"):
                stack.enter_context(patch.object(os, name, return_value=61001))
            stack.enter_context(patch.object(os, "getgroups", return_value=[61001]))
            stack.enter_context(patch.object(os, "getpid", return_value=1))
            filesystem = stack.enter_context(patch.object(os, "statvfs", return_value=Mock(f_flag=os.ST_RDONLY)))
            access = stack.enter_context(patch.object(os, "access", return_value=True))
            exists = stack.enter_context(patch.object(os.path, "exists", return_value=False))
            worker.check_environment(61001)
            with self.assertRaisesRegex(RuntimeError, "identity"):
                worker.check_environment(0)
            filesystem.return_value.f_flag = 0
            with self.assertRaisesRegex(RuntimeError, "image"):
                worker.check_environment(61001)
            filesystem.return_value.f_flag = os.ST_RDONLY
            exists.return_value = True
            with self.assertRaisesRegex(RuntimeError, "host resource"):
                worker.check_environment(61001)
            exists.return_value = False
            access.side_effect = [True, False]
            with self.assertRaisesRegex(RuntimeError, "workspace"):
                worker.check_environment(61001)

    def test_status_channel_and_hook_failure(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(worker, "CHANNEL", Path(tmp)):
            state = Path(tmp) / "state"
            state.write_bytes(b"-")
            worker.report("state", b"W")
            self.assertEqual(state.read_bytes(), b"W")
            with patch.object(os, "pwrite", return_value=0), self.assertRaises(OSError):
                worker.report("state", b"L")
            self.assertEqual(worker.main(["job"]), 0)
            job = Path(tmp) / "job"
            job.touch()
            with patch.dict(os.environ, {"GITHUB_RUN_ATTEMPT": "4294967296",
                                         "GITHUB_REPOSITORY": "example/project"}):
                self.assertEqual(worker.main(["job"]), 0)
                self.assertEqual(host.job_metadata(job.read_bytes())["attempt"], 0)

    def test_network_handshake_uses_server_hostname(self):
        with patch.object(worker.ssl, "create_default_context") as context, \
                patch.object(worker.socket, "create_connection") as connect:
            worker.check_network()
            connect.assert_called_once_with(("api.github.com", 443), timeout=6)
            context.return_value.wrap_socket.assert_called_once_with(
                connect.return_value.__enter__.return_value, server_hostname="api.github.com")

    def test_reader_refuses_non_fifo(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(worker, "CHANNEL", Path(tmp)):
            (Path(tmp) / "jit").touch()
            with self.assertRaisesRegex(OSError, "invalid channel"):
                worker.receive()

    def test_reader_handles_short_reads_and_corrupt_frames(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(worker, "CHANNEL", Path(tmp)), \
                patch.object(worker, "report"), patch.object(worker.select, "poll") as wait:
            os.mkfifo(Path(tmp) / "jit")
            wait.return_value.poll.side_effect = [[], [True], [True]]
            with patch.object(worker.os, "read", side_effect=[b"e3", b"0=\n"]):
                self.assertEqual(worker.receive(), "e30=")
            wait.return_value.poll.side_effect = None
            wait.return_value.poll.return_value = [True]
            for data, error in ((b"", EOFError), (b"\n", ValueError), (b"a" * (worker.MAX_JIT + 1), ValueError)):
                with patch.object(worker.os, "read", return_value=data), self.assertRaises(error):
                    worker.receive()
            with patch.object(worker.time, "monotonic", side_effect=[0, 301]), self.assertRaises(TimeoutError):
                worker.receive()

    def test_monitor_reaps_orphans_and_ignores_job_output(self):
        listener = Mock(pid=36)
        listener.stdout.fileno.return_value = 10
        with patch.object(worker, "report") as report, patch.object(worker.select, "poll") as wait, \
                patch.object(os, "read", side_effect=[b"Running job: test", b"Listening for Jobs", b""]), \
                patch.object(os, "waitpid", side_effect=[(38, 0), (0, 0), (0, 0), (0, 0), (36, 0)]):
            wait.return_value.poll.side_effect = [[True], [True], [True], []]
            self.assertEqual(worker.monitor(listener), 0)
            report.assert_called_once_with("state", b"B")
            listener.stdout.close.assert_called_once()

    def test_sandbox_exit_codes(self):
        with patch.object(worker.signal, "signal"), patch.object(worker.os, "umask"), \
                patch.object(worker, "check_environment"), patch.object(worker, "check_network"), \
                patch.object(worker, "report") as report, patch.object(worker, "launch") as launch, \
                patch.object(worker, "monitor", return_value=0):
            self.assertEqual(worker.main(["init", "61001"]), 0)
            report.assert_called_with("state", b"D")
            launch.side_effect = OSError("registration unavailable")
            self.assertEqual(worker.main(["init", "61001"]), 1)
            report.assert_called_with("state", b"F")

    def test_idle_termination_exits_cleanly_without_claiming_a_completed_job(self):
        with patch.object(worker.signal, "signal") as install, patch.object(worker.os, "umask"), \
                patch.object(worker, "check_environment"), patch.object(worker, "check_network"), \
                patch.object(worker, "report") as report, patch.object(worker, "launch") as launch:
            launch.side_effect = lambda: install.call_args.args[1](worker.signal.SIGTERM, None)
            with self.assertRaises(SystemExit) as stopped:
                worker.main(["init", "61001"])
            self.assertEqual(stopped.exception.code, 0)
            report.assert_not_called()


if __name__ == "__main__":
    unittest.main()
