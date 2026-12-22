use runfob_core::{System, Worker};

pub(crate) const MAX_SLOTS: u8 = 16;
const GIB: u64 = 1 << 30;
const HOST_MEMORY: u64 = GIB;
const SLOT_MEMORY: u64 = 4 * GIB;
pub(crate) const SLOT_SCRATCH: u64 = 2 * GIB;
const SLOT_CPUS: f64 = 2.0;
const HOST_CPUS: f64 = 0.5;

/// Initial worker ceiling and all resources tied for the smallest budget.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capacity {
    pub workers: u8,
    pub reason: String,
}

fn cpu_slots(system: &System) -> u64 {
    if !system.effective_cpus.is_finite() {
        return 0;
    }
    ((system.effective_cpus - HOST_CPUS).max(0.0) / SLOT_CPUS).floor() as u64
}

/// Compute the boot budget after loading packs and before launching listeners.
/// A zero operator cap means automatic sizing. Pausing is a separate control.
pub fn capacity(system: &System, cap: u8) -> Capacity {
    let limits = [
        ("CPU", cpu_slots(system)),
        (
            "memory",
            system.available_bytes.saturating_sub(HOST_MEMORY) / SLOT_MEMORY,
        ),
        ("workspace", system.scratch_free_bytes / SLOT_SCRATCH),
        (
            "worker limit",
            u64::from(if cap == 0 {
                MAX_SLOTS
            } else {
                cap.min(MAX_SLOTS)
            }),
        ),
    ];
    let workers = limits.iter().map(|(_, slots)| *slots).min().unwrap();
    let reason = limits
        .iter()
        .filter_map(|(name, slots)| (*slots == workers).then_some(*name))
        .collect::<Vec<_>>()
        .join(" + ");
    Capacity {
        workers: workers as u8,
        reason,
    }
}

/// Check room for one more registration, subject to the supervisor's boot and
/// operator ceilings. Pass every reserved slot, including starting, draining
/// and quarantined slots. Remove reservations only once cleanup is confirmed.
///
/// Current usage is already reflected in free counters. Charge only the
/// remaining fraction of each commitment. Missing measurements get no credit.
/// Each 4 GiB slot *includes* its 2 GiB tmpfs, so the two checks are independent.
pub fn can_admit(system: &System, committed: &[Worker]) -> bool {
    if system.memory_pressure
        || committed.len() >= MAX_SLOTS as usize
        || cpu_slots(system) <= committed.len() as u64
    {
        return false;
    }
    let mut memory = HOST_MEMORY + SLOT_MEMORY;
    let mut scratch = SLOT_SCRATCH;
    for worker in committed {
        memory += SLOT_MEMORY.saturating_sub(worker.memory_bytes.unwrap_or_default());
        scratch += SLOT_SCRATCH.saturating_sub(worker.scratch_bytes.unwrap_or_default());
    }
    system.available_bytes >= memory && system.scratch_free_bytes >= scratch
}
