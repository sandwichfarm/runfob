use super::*;
use runfob_core::{Worker, WorkerState};
use tempfile::{TempDir, tempdir};

const GIB: u64 = 1 << 30;
const SLICE: &str = "sys/fs/cgroup/system.slice";
const SERVICE: &str = "sys/fs/cgroup/system.slice/runfob.service";

fn budget() -> System {
    System {
        effective_cpus: 8.0,
        available_bytes: 13 * GIB,
        scratch_free_bytes: 8 * GIB,
        ..System::default()
    }
}

#[test]
fn matches_review_calculator_and_reports_ties() {
    let mut system = budget();
    assert_eq!(
        capacity(&system, 4),
        Capacity {
            workers: 3,
            reason: "CPU + memory".into()
        }
    );
    assert_eq!(capacity(&system, 0), capacity(&system, 4));
    assert_eq!(capacity(&system, 1).reason, "worker limit");
    system.available_bytes = 10 * GIB;
    assert_eq!(
        capacity(&system, 4),
        Capacity {
            workers: 2,
            reason: "memory".into()
        }
    );
    system.scratch_free_bytes = 2 * GIB;
    assert_eq!(
        capacity(&system, 4),
        Capacity {
            workers: 1,
            reason: "workspace".into()
        }
    );
}

#[test]
fn exactly_one_worker_or_none() {
    for (cpus, free, scratch, expected) in [
        (2.5, 5 * GIB, 2 * GIB, 1),
        (2.49999, 5 * GIB, 2 * GIB, 0),
        (2.5, 5 * GIB - 1, 2 * GIB, 0),
        (2.5, 5 * GIB, 2 * GIB - 1, 0),
        (0.25, 0, 0, 0),
        (f64::INFINITY, u64::MAX, u64::MAX, 0),
        (f64::NAN, u64::MAX, u64::MAX, 0),
    ] {
        let host = System {
            effective_cpus: cpus,
            available_bytes: free,
            scratch_free_bytes: scratch,
            ..budget()
        };
        assert_eq!(capacity(&host, 0).workers, expected);
        assert_eq!(can_admit(&host, &[]), expected == 1);
    }
    let huge = System {
        effective_cpus: 512.,
        available_bytes: u64::MAX,
        scratch_free_bytes: u64::MAX,
        ..budget()
    };
    for limit in [0, 16, 255] {
        assert_eq!(capacity(&huge, limit).workers, 16);
    }
    assert!(can_admit(&huge, &vec![Worker::default(); 15]));
    assert!(!can_admit(&huge, &vec![Worker::default(); 16]));
}

#[test]
fn ledger_counts_only_remaining_commitments_and_includes_idle_slots() {
    let mut host = budget();
    let mut jobs = vec![
        Worker {
            state: WorkerState::Idle,
            ..Worker::default()
        },
        Worker {
            state: WorkerState::Running,
            memory_bytes: Some(3 * GIB),
            scratch_bytes: Some(GIB),
            ..Worker::default()
        },
    ];
    // New worker (4) + host (1) + idle (4) + running (1 left). Scratch = 2+2+1.
    host.available_bytes = 10 * GIB;
    host.scratch_free_bytes = 5 * GIB;
    assert!(can_admit(&host, &jobs));
    host.available_bytes -= 1;
    assert!(!can_admit(&host, &jobs));
    host.available_bytes += 1;
    host.scratch_free_bytes -= 1;
    assert!(!can_admit(&host, &jobs));
    host.scratch_free_bytes += 1;
    host.memory_pressure = true;
    assert!(!can_admit(&host, &jobs));
    host.memory_pressure = false;
    jobs[0].state = WorkerState::Cleaning;
    jobs[1].memory_bytes = Some(u64::MAX);
    host.available_bytes = 9 * GIB - 1;
    assert!(!can_admit(&host, &jobs));
    host.available_bytes += 1;
    host.effective_cpus = 6.49;
    assert!(!can_admit(&host, &jobs));
    host.effective_cpus = 6.5;
    assert!(can_admit(&host, &jobs));
}

struct Host(TempDir);

impl Host {
    fn new() -> Self {
        let host = Self(tempdir().unwrap());
        for (path, data) in [
            ("proc/uptime", "10.10 70.0\n"),
            ("proc/stat", "cpu 100 1 4 200 50 0 0 2 50 1\ncpu0 100"),
            (
                "proc/cpuinfo",
                "processor\t: 0\nmodel name\t: Example CPU\n",
            ),
            (
                "proc/meminfo",
                "MemTotal:       16777216 kB\nMemFree:  12 kB\nMemAvailable: 13631488 kB\n",
            ),
            (
                "proc/self/status",
                "Name:\trunfob\nCpus_allowed_list:\t0-3,6,9-11\n",
            ),
            ("proc/self/cgroup", "0::/system.slice/runfob.service\n"),
            (
                "proc/self/mountinfo",
                "15 0 1:1 / / rw - overlay overlay rw\n16 15 0:12 / /run rw - tmpfs tmpfs rw",
            ),
            (
                "sys/fs/cgroup/cgroup.controllers",
                "cpu cpuset memory pids\n",
            ),
            (
                "sys/fs/cgroup/system.slice/runfob.service/cpu.max",
                "max 100000\n",
            ),
            ("sys/fs/cgroup/system.slice/memory.max", "max\n"),
            (
                "proc/net/route",
                "Iface Destination Gateway Flags RefCnt Use Metric Mask\neth1 00000000 0100000A 0003 0 0 200 00000000\neth0 00000000 010200C0 0003 0 0 100 00000000\n",
            ),
            ("sys/class/net/eth0/ifindex", "2\n"),
        ] {
            host.write(path, data);
        }
        host.traffic(500, 700);
        host
    }
    fn write(&self, file: &str, data: impl AsRef<[u8]>) {
        let path = self.0.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, data).unwrap();
    }
    fn remove(&self, file: &str) {
        fs::remove_file(self.0.path().join(file)).unwrap();
    }
    fn traffic(&self, rx: u64, tx: u64) {
        self.write("proc/net/dev",format!("Inter-| Receive | Transmit\n veth1: 9999 1 2 3 4 5 6 7 999999\n eth0: {rx} 1 2 3 4 5 6 7 {tx} 1 2 3 4 5 6 7\n"));
    }
    fn sample(&self, monitor: &mut Monitor) -> Result<System> {
        monitor.sample_at(
            self.0.path(),
            &[
                ("eth1".into(), "10.0.0.2".parse().unwrap()),
                ("eth0".into(), "192.0.2.42".parse().unwrap()),
                ("eth0".into(), "fe80::a".parse().unwrap()),
                ("eth0".into(), "2001:db8::1".parse().unwrap()),
            ],
        )
    }
}

#[test]
fn one_uplink_monotonic_rates_and_baselines() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(s.uptime_secs, 10);
    assert_eq!(s.model, "Example CPU");
    assert_eq!(s.effective_cpus, 8.);
    assert_eq!(s.memory_bytes, 16 * GIB);
    assert_eq!(s.available_bytes, 13 * GIB);
    assert_eq!(s.scratch_bytes, 16 * GIB);
    assert_eq!(s.scratch_free_bytes, 13 * GIB);
    assert_eq!(s.samples[0].memory_bytes, Some(3 * GIB));
    assert_eq!(s.interface, "eth0");
    assert_eq!(s.address, "192.0.2.42");
    assert_eq!(s.gateway, "192.0.2.1");
    assert_eq!((s.cpu_pct, s.rx_bps, s.tx_bps), (None, None, None));
    host.write("proc/uptime", "11.60 72.0");
    host.write("proc/stat", "cpu 110 1 4 225 55 0 0 2 60 1");
    host.traffic(2000, 1000);
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(
        (s.cpu_pct, s.rx_bps, s.tx_bps),
        (Some(25.), Some(1000), Some(200))
    );
    assert_eq!(s.samples[1].tx_bps, Some(200));
    // Zero elapsed time, reset counters and a missing reading all yield gaps.
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!((s.cpu_pct, s.rx_bps, s.samples.len()), (None, None, 2));
    host.write("proc/uptime", "12.60 72.0");
    host.traffic(15, 1000);
    host.write("proc/stat", "cpu 11 1 4 250 65 0 0 2");
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!((s.cpu_pct, s.rx_bps, s.tx_bps), (None, None, Some(0)));
    host.write("proc/uptime", "13.60");
    host.write("sys/class/net/eth0/ifindex", "8");
    host.traffic(120, 1580);
    assert_eq!(host.sample(&mut monitor).unwrap().rx_bps, None);
    host.write("proc/net/dev", "eth0: partial");
    host.write("proc/stat", "cpu1 20 30");
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!((s.cpu_pct, s.rx_bps), (None, None));
    host.remove("proc/net/route");
    assert!(host.sample(&mut monitor).unwrap().interface.is_empty());
}

#[test]
fn rejects_down_loopback_and_invalid_routes_and_supports_ipv6() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    let route = "proc/net/route";
    for (interface, flags) in [
        ("eth0", "0000"),
        ("lo", "0001"),
        ("eth0", "0201"),
        ("../bad", "0001"),
        ("too_long_for_a_linux_link", "0001"),
    ] {
        host.write(
            route,
            format!("{interface} 00000000 00000000 {flags} 0 0 10 00000000"),
        );
        assert_eq!(host.sample(&mut monitor).unwrap().interface, "");
    }
    host.write("proc/net/ipv6_route", concat!(
        "broken\n",
        "00000000000000000000000000000001 00 0 00 0 01 0 0 01 lo\n",
        "00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000064 00000000 00000000 00000003 eth0\n",
    ));
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(s.interface, "eth0");
    assert_eq!(s.gateway, "fe80::1");
    assert_eq!(s.address, "2001:db8::1");
    host.write(route, "eth0 00000000 00000000 0001 0 0 1 00000000");
    let s = host.sample(&mut monitor).unwrap();
    assert!(s.gateway.is_empty());
    assert_eq!(s.address, "192.0.2.42");
}

#[test]
fn tightest_ancestor_wins_and_masks_intersect_by_cpu_id() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    host.write("sys/devices/system/cpu/online", "0-7,9,10");
    host.write(&format!("{SLICE}/cpuset.cpus.effective"), "2-10");
    host.write(&format!("{SERVICE}/cpuset.cpus.effective"), "0-3,6,11");
    host.write(&format!("{SLICE}/cpu.max"), "550000 100000");
    host.write(&format!("{SERVICE}/memory.max"), (10 * GIB).to_string());
    host.write(&format!("{SERVICE}/memory.current"), GIB.to_string());
    host.write(&format!("{SLICE}/memory.max"), (12 * GIB).to_string());
    host.write(&format!("{SLICE}/memory.current"), (5 * GIB).to_string());
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(s.effective_cpus, 3.);
    assert_eq!((s.memory_bytes, s.available_bytes), (10 * GIB, 7 * GIB));
    host.write(&format!("{SLICE}/cpu.max"), "250000 100000");
    host.write(&format!("{SERVICE}/cpu.max"), "600000 100000");
    assert_eq!(host.sample(&mut monitor).unwrap().effective_cpus, 2.5);
    host.write(&format!("{SLICE}/memory.current"), (13 * GIB).to_string());
    assert_eq!(host.sample(&mut monitor).unwrap().available_bytes, 0);
    host.write("proc/self/cgroup", "0::/\n");
    host.write("sys/fs/cgroup/cpu.max", "150000 100000");
    assert_eq!(host.sample(&mut monitor).unwrap().effective_cpus, 1.5);
}

#[test]
fn memory_pressure_uses_hysteresis_and_holds_after_new_events() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    let events = format!("{SLICE}/memory.events");
    host.write(&events, "low 1\nhigh 8\nmax 2\noom 0\noom_kill 0\nextra");
    let psi = "proc/pressure/memory";
    for (some, full, blocked) in [
        (0., 0., false),
        (10., 0., true),
        (7., 0., true),
        (4., 0., false),
        (0., 1., true),
        (0., 0.4, false),
    ] {
        host.write(psi,format!("some avg10={some} avg60=4 avg300=0 total=100\nfull avg10={full} total=100\nunknown avg10=99"));
        let s = host.sample(&mut monitor).unwrap();
        assert_eq!(s.memory_pressure, blocked);
        assert_ne!(can_admit(&s, &[]), blocked);
    }
    host.write(
        &format!("{SLICE}/memory.pressure"),
        "some total=4 avg10=11.2",
    );
    assert!(host.sample(&mut monitor).unwrap().memory_pressure);
    host.remove(&format!("{SLICE}/memory.pressure"));
    host.write(&events, "high 8\nmax 2\noom 1");
    for (now, blocked) in [("12", true), ("21.99", true), ("22", false)] {
        host.write("proc/uptime", now);
        assert_eq!(host.sample(&mut monitor).unwrap().memory_pressure, blocked);
    }
}

#[test]
fn malformed_or_unreadable_budget_inputs_fail_closed() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    for (file, value) in [
        ("proc/uptime", "not-a-number"),
        ("proc/uptime", "NaN"),
        ("proc/uptime", ""),
        ("proc/uptime", "-1"),
        ("proc/meminfo", "MemTotal: 1048576 kB"),
        ("proc/meminfo", "MemTotal: 18446744073709551615 kB"),
        ("proc/self/status", "Cpus_allowed_list: 8-2"),
        ("proc/self/status", "Cpus_allowed_list: ?"),
        ("proc/self/status", "Cpus_allowed_list: 1-z"),
        ("proc/self/status", "Name: runfob"),
        ("proc/self/cgroup", "7:cpuset:/"),
        ("proc/self/cgroup", "0::/../../elsewhere"),
        ("proc/self/cgroup", "0::/vanished"),
        ("sys/fs/cgroup/system.slice/runfob.service/cpu.max", "600 0"),
        ("sys/fs/cgroup/system.slice/runfob.service/cpu.max", "max"),
        ("sys/fs/cgroup/system.slice/runfob.service/cpu.max", ""),
        ("sys/fs/cgroup/system.slice/runfob.service/cpu.max", "max ?"),
        ("sys/fs/cgroup/system.slice/runfob.service/cpu.max", "? 100"),
        ("sys/fs/cgroup/system.slice/memory.max", "bad"),
        ("sys/fs/cgroup/system.slice/memory.max", "8000"),
    ] {
        let original = fs::read(host.0.path().join(file)).unwrap();
        host.write(file, value);
        assert!(host.sample(&mut monitor).is_err(), "{file} {value}");
        host.write(file, original);
    }
    fs::create_dir(host.0.path().join(SLICE).join("cpu.max")).unwrap();
    assert!(host.sample(&mut monitor).is_err());
    fs::remove_dir(host.0.path().join(SLICE).join("cpu.max")).unwrap();
    host.remove("sys/fs/cgroup/cgroup.controllers");
    assert!(host.sample(&mut monitor).is_err());
}

#[test]
fn ring_tracks_one_minute_expires_gaps_and_resets_at_reboot() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    host.write(
        "proc/cpuinfo",
        format!("Hardware: A\x1bB\t\u{202e}{}", "x".repeat(150)),
    );
    for second in 0..=60 {
        host.write("proc/uptime", second.to_string());
        let s = host.sample(&mut monitor).unwrap();
        assert_eq!(s.samples.len(), (second + 1).min(60));
    }
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(s.model.len(), 96);
    assert!(s.model.starts_with("ABx"));
    assert_eq!(s.samples[0].elapsed_secs, 1);
    assert_eq!(s.samples[59].elapsed_secs, 60);
    host.write("proc/uptime", "120.00");
    host.remove("proc/cpuinfo");
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!(s.samples.len(), 1);
    assert!(s.model.is_empty());
    host.write("proc/uptime", "4");
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!((s.samples.len(), s.rx_bps), (1, None));
}

#[test]
fn scratch_counts_only_mounted_worker_filesystems() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    host.write(
        "proc/meminfo",
        "MemTotal: 16777216 kB\nMemAvailable: 16777216 kB\n",
    );
    host.write(
        "proc/self/mountinfo",
        concat!(
            "16 15 0:15 / /run/runfob/slots/0/scratch rw - tmpfs tmpfs rw\n",
            "17 15 0:16 / /run/runfob/slots/17/scratch rw - tmpfs tmpfs rw\n",
            "18 15 0:17 / /run/runfob/slots/1/scratch rw - tmpfs tmpfs rw\n",
            "19 15 0:18 / /run/runfob/slots/1/scratch/work rw - tmpfs tmpfs rw\n",
        ),
    );
    // A vanished mount gets debited its full allowance until the next sample.
    assert_eq!(
        host.sample(&mut monitor).unwrap().scratch_free_bytes,
        14 * GIB
    );
    fs::create_dir_all(host.0.path().join("run/runfob/slots/1/scratch")).unwrap();
    let free = host.sample(&mut monitor).unwrap().scratch_free_bytes;
    assert!((14 * GIB..=16 * GIB).contains(&free));
}

#[test]
fn public_monitor_reads_a_live_linux_host_or_reports_missing_procfs() {
    let result = Monitor::default().sample();
    if !Path::new("/sys/fs/cgroup/cgroup.controllers").is_file()
        || !fs::read_to_string("/proc/self/cgroup")
            .unwrap_or_default()
            .lines()
            .any(|line| line.starts_with("0::/") && !line.contains("/../"))
    {
        assert!(result.is_err());
    } else {
        let system =
            result.expect("Linux cgroup v2 host should have readable pressure and capacity data");
        assert!(system.memory_bytes >= system.available_bytes);
        assert!(system.effective_cpus.is_finite());
        assert_eq!(system.samples.len(), 1);
        assert_eq!(system.cpu_pct, None);
    }
}

#[test]
fn vanished_and_unreadable_files_never_increase_capacity() {
    let mut monitor = Monitor::default();
    for file in [
        "proc/uptime",
        "proc/meminfo",
        "proc/self/status",
        "proc/self/cgroup",
        "proc/self/mountinfo",
    ] {
        let host = Host::new();
        host.remove(file);
        assert!(host.sample(&mut monitor).is_err(), "{file}");
    }
    for file in [
        "sys/devices/system/cpu/online",
        "sys/fs/cgroup/cpuset.cpus.effective",
        "sys/fs/cgroup/memory.max",
    ] {
        let host = Host::new();
        host.write(file, "bad");
        assert!(host.sample(&mut monitor).is_err(), "{file}");
        host.remove(file);
        fs::create_dir(host.0.path().join(file)).unwrap();
        assert!(host.sample(&mut monitor).is_err(), "{file}");
    }
    let host = Host::new();
    host.write(&format!("{SLICE}/memory.max"), "12345");
    host.write(&format!("{SLICE}/memory.current"), "unknown");
    assert!(host.sample(&mut monitor).is_err());
}

#[test]
fn optional_sources_can_be_absent_or_malformed_without_fabricating_samples() {
    let host = Host::new();
    let mut monitor = Monitor::default();
    host.write(
        "proc/net/route",
        concat!(
            "eth0 00000000 invalid 0001 0 0 1 00000000\n",
            "eth0 00000000 00000000 0001 0 0 ? 00000000\n",
            "eth0 00000000 00000000 ???? 0 0 1 00000000\n",
        ),
    );
    host.write(
        "proc/net/ipv6_route",
        concat!(
            "z 00 0 00 0 01 0 0 01 lo\n",
            "0 00 0 00 z 01 0 0 01 lo\n",
            "0 00 0 00 0 ?? 0 0 01 lo\n",
        ),
    );
    host.write("proc/pressure/memory", "some avg10=?");
    host.write(
        "proc/self/mountinfo",
        concat!(
            "bad mount record\n",
            "1 - tmpfs tmpfs rw\n",
            "18 15 0:17 / /run/runfob/slots/oops/scratch rw - tmpfs tmpfs rw\n",
        ),
    );
    let s = host.sample(&mut monitor).unwrap();
    assert!(s.interface.is_empty());
    assert_eq!(s.rx_bps, None);
    host.write(
        "proc/net/route",
        "eth0 00000000 00000000 0001 0 0 1 00000000",
    );
    for (cpu, dev) in [
        ("", "eth0:"),
        (" ", "eth0: 1"),
        ("cpu 3", "eth0: 1 2 3 4 5 6 7 8 xx"),
        ("cpu ?", "eth0: ?"),
    ] {
        host.write("proc/stat", cpu);
        host.write("proc/net/dev", dev);
        let s = monitor.sample_at(host.0.path(), &[]).unwrap();
        assert!(s.address.is_empty());
        assert_eq!((s.cpu_pct, s.rx_bps, s.tx_bps), (None, None, None));
    }
    host.remove("proc/net/dev");
    host.remove("proc/stat");
    let s = host.sample(&mut monitor).unwrap();
    assert_eq!((s.cpu_pct, s.rx_bps, s.tx_bps), (None, None, None));
}
