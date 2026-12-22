//! Fictional orchard/api data from the approved runfob design review.
//! This module is compiled only into the screenshot example and tests.

use runfob_ui::*;

const GIB: f64 = 1_073_741_824.;
const MIB: u64 = 1_048_576;
const REPO: &str = "orchard/api";
const BOOT: &str = "review-boot";
const MIDNIGHT: u64 = 1_767_225_600; // 2026-01-01 UTC

// Job, slot, duration, mean CPU as a fraction of a two-core quota,
// peak GiB, inbound MiB, outbound MiB. Outcomes are keyed by row below.
const ROWS: [(usize, u8, u32, f64, f64, u64, u64); 24] = [
    (0, 1, 372, 80.5, 2.8, 154, 38),
    (1, 2, 243, 64.5, 1.9, 87, 6),
    (2, 3, 54, 39., 0.7, 24, 1),
    (3, 3, 126, 45.5, 1.1, 62, 18),
    (1, 2, 201, 57., 1.7, 66, 8),
    (0, 1, 409, 81.5, 3.1, 217, 40),
    (4, 2, 188, 79., 2.1, 103, 22),
    (5, 3, 96, 55., 1.3, 46, 3),
    (2, 1, 63, 32.5, 0.8, 31, 1),
    (1, 2, 81, 41.5, 1.2, 68, 1),
    (4, 1, 153, 74.5, 2.2, 107, 21),
    (0, 3, 348, 85.5, 2.9, 191, 41),
    (3, 2, 113, 52., 1., 55, 17),
    (5, 1, 119, 61., 1.5, 49, 5),
    (2, 3, 46, 37., 0.7, 28, 2),
    (1, 1, 212, 66.5, 2., 70, 6),
    (0, 2, 293, 88., 3.4, 228, 2),
    (5, 3, 83, 66., 1.1, 53, 4),
    (4, 2, 197, 78.5, 2.5, 121, 26),
    (3, 1, 132, 42.5, 1.2, 67, 16),
    (0, 3, 387, 79.5, 2.7, 196, 36),
    (2, 2, 61, 40.5, 0.8, 32, 1),
    (1, 1, 258, 68.5, 2.3, 82, 6),
    (5, 3, 105, 64., 1.2, 59, 3),
];

const JOBS: [(&str, &str, &str, [&str; 5]); 6] = [
    (
        "Build Linux x64",
        "Release",
        "main",
        [
            "Check out",
            "Restore cache",
            "Compile",
            "Package",
            "Upload artifact",
        ],
    ),
    (
        "Integration tests",
        "Checks",
        "feat/cache",
        [
            "Check out",
            "Install dependencies",
            "Start fixtures",
            "Run tests",
            "Collect reports",
        ],
    ),
    (
        "Lint and format",
        "Checks",
        "fix/paths",
        [
            "Check out",
            "Install dependencies",
            "Lint",
            "Check formatting",
            "Report",
        ],
    ),
    (
        "Publish docs",
        "Pages",
        "main",
        [
            "Check out",
            "Install dependencies",
            "Build site",
            "Check links",
            "Upload pages",
        ],
    ),
    (
        "Build CLI",
        "Release",
        "main",
        [
            "Check out",
            "Restore cache",
            "Compile",
            "Strip symbols",
            "Upload CLI",
        ],
    ),
    (
        "Unit tests",
        "Checks",
        "feat/cache",
        [
            "Check out",
            "Install dependencies",
            "Prepare fixtures",
            "Run tests",
            "Collect coverage",
        ],
    ),
];

fn job(i: usize, commit: String) -> Job {
    let (name, workflow, git_ref, _) = JOBS[i];
    Job {
        name: name.into(),
        repo: REPO.into(),
        workflow: workflow.into(),
        git_ref: git_ref.into(),
        commit,
        attempt: 1,
        ..Default::default()
    }
}

fn run(i: usize) -> Run {
    let (index, slot, secs, cpu, peak, rx, tx) = ROWS[i];
    let id = 1847 - i as u64;
    let outcome = match i {
        1 | 16 => Outcome::Failed,
        9 => Outcome::Canceled,
        _ => Outcome::Passed,
    };
    let end = match i {
        1 => 3,
        9 | 16 => 2,
        _ => 4,
    };
    let shares = if matches!(index, 0 | 4) {
        [3, 12, 68, 7, 10]
    } else {
        [4, 18, 12, 58, 8]
    };
    let mut start = 0;
    let mut steps = Vec::new();
    for (n, &share) in shares.iter().enumerate().take(end + 1) {
        let duration = if n == end {
            secs - start
        } else {
            (secs * share / 100).max(1)
        };
        steps.push(Step {
            name: JOBS[index].3[n].into(),
            start_secs: start,
            duration_secs: duration,
            outcome: if n == end { outcome } else { Outcome::Passed },
        });
        start += duration;
    }
    let samples = (0..=secs)
        .step_by(secs.div_ceil(115) as usize)
        .map(|elapsed_secs| {
            let t = f64::from(elapsed_secs);
            let x = t / f64::from(secs);
            let noise = ((0.6 * (t + id as f64)).cos() + (0.2 * (t + 2. * id as f64)).cos()) * 0.13;
            let load = 1. - 0.28 * (std::f64::consts::TAU * x).cos() + noise * 0.65;
            let mem = (0.18 + x * 0.96).min(0.95) + noise * 0.16;
            Sample {
                elapsed_secs,
                cpu_pct: Some((cpu * load).min(100.)),
                memory_bytes: Some((peak * GIB * mem) as u64),
                rx_bps: Some(
                    (rx as f64 * MIB as f64 * (if x < 0.24 { 3. } else { 0.14 } + noise.abs())
                        / f64::from(secs)) as u64,
                ),
                tx_bps: Some(
                    (tx as f64 * MIB as f64 * (if x > 0.88 { 7. } else { 0.04 } + noise.abs())
                        / f64::from(secs)) as u64,
                ),
            }
        })
        .collect();
    Run {
        id,
        boot_id: BOOT.into(),
        slot,
        job: job(
            index,
            format!("{:07x}", (id * 49273 + 12346789) % 0xfffffff),
        ),
        started: MIDNIGHT + 18 * 3600 + 21 * 60 + 17 - i as u64 * 318 - u64::from(secs),
        duration_secs: secs,
        outcome,
        avg_cpu_pct: Some(cpu),
        peak_memory_bytes: Some((peak * GIB) as u64),
        rx_bytes: Some(rx * MIB),
        tx_bytes: Some(tx * MIB),
        steps,
        samples,
    }
}

fn system() -> System {
    let cpu = [
        14, 20, 19, 24, 16, 19, 26, 21, 24, 28, 33, 19, 20, 27, 19, 14, 16, 18, 12, 17, 29, 25, 19,
        31, 34, 25, 26, 30, 20, 24, 18, 22, 32, 28, 19, 25, 28, 26, 20, 23, 27, 31,
    ];
    let rx = [
        3, 5, 4, 8, 7, 10, 7, 4, 10, 9, 13, 20, 4, 5, 3, 7, 6, 9, 7, 27, 18, 14, 3, 4, 12, 7, 24,
        5, 11, 15, 12, 31, 33, 6, 8, 9, 7, 22, 17, 16, 10, 4,
    ];
    let samples = (0..cpu.len())
        .map(|i| Sample {
            elapsed_secs: i as u32,
            cpu_pct: Some(if i == 41 { 37. } else { cpu[i] as f64 * 2.5 }),
            rx_bps: Some(if i == 41 {
                19_700_000
            } else {
                rx[i] * 1_000_000
            }),
            tx_bps: Some(if i == 41 {
                4_800_000
            } else {
                rx[(i + 7) % rx.len()] * 455_000
            }),
            ..Default::default()
        })
        .collect();
    System {
        model: "8-core x86-64 workstation".into(),
        effective_cpus: 8.,
        cpu_pct: Some(37.),
        memory_bytes: (16. * GIB) as u64,
        available_bytes: (7.6 * GIB) as u64,
        scratch_bytes: (6. * GIB) as u64,
        scratch_free_bytes: (4.3 * GIB) as u64,
        interface: "enp3s0".into(),
        address: "192.168.1.42".into(),
        gateway: "192.168.1.1".into(),
        rx_bps: Some(19_700_000),
        tx_bps: Some(4_800_000),
        uptime_secs: 8400,
        samples,
        ..Default::default()
    }
}

pub fn sample() -> Ui {
    let mut runs: Vec<Run> = (0..ROWS.len()).map(run).collect();
    for i in 0..12 {
        let mut earlier = run(i + 4);
        earlier.boot_id = "saved-boot".into();
        earlier.id = 1823 - i as u64;
        earlier.started = MIDNIGHT - 86_400 + 42600 - i as u64 * 460;
        runs.push(earlier);
    }
    Ui::new(Snapshot {
        boot_id: BOOT.into(),
        target: REPO.into(),
        online: true,
        capacity: 3,
        auto_capacity: 3,
        limit_reason: "Three workers fit after reserving two CPU cores for the host.".into(),
        tools: vec!["Rust".into(), "Node.js".into(), "Python".into()],
        labels: vec!["linux".into(), "X64".into(), "runfob".into()],
        system: system(),
        workers: vec![
            Worker {
                slot: 1,
                state: WorkerState::Running,
                job: Some(job(0, "0a4fe58".into())),
                elapsed_secs: 348,
                cpu_pct: Some(84.),
                memory_bytes: Some((2.3 * GIB) as u64),
                scratch_bytes: Some((1.1 * GIB) as u64),
                rx_bytes: Some(191 * MIB),
                tx_bytes: Some(14 * MIB),
                ..Default::default()
            },
            Worker {
                slot: 2,
                state: WorkerState::Running,
                job: Some(job(1, "ef7210b".into())),
                elapsed_secs: 136,
                cpu_pct: Some(61.5),
                memory_bytes: Some((1.6 * GIB) as u64),
                scratch_bytes: Some((0.6 * GIB) as u64),
                rx_bytes: Some(68 * MIB),
                tx_bytes: Some(4 * MIB),
                ..Default::default()
            },
            Worker {
                slot: 3,
                state: WorkerState::Idle,
                cpu_pct: Some(0.),
                memory_bytes: Some((0.2 * GIB) as u64),
                ..Default::default()
            },
        ],
        runs,
        ..Default::default()
    })
}
