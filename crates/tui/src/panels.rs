use crate::vt::*;
use runfob_ui::{Setting, Ui};

pub fn settings(vt: &mut Console<'_>, ui: &Ui) {
    let snap = &ui.snapshot;
    let s = &snap.settings;
    let options = ui.settings();
    let scope = if snap.detached {
        "Session only / USB detached"
    } else {
        "Current session"
    };
    vt.pair(vt.top, "SETTINGS", scope, KEY);
    let mut first = vt.top + 1;
    if vt.h >= 20 {
        vt.rule(first, '-');
        first += 1;
    }
    let bottom = vt.end - if vt.h >= 20 { 3 } else { 1 };
    for (n, i) in window(options.len(), ui.setting, bottom - first).enumerate() {
        let option = options[i];
        let value = match option {
            Setting::Workers if s.workers == 0 => {
                format!("auto / {}", snap.auto_capacity.max(snap.capacity))
            }
            Setting::Workers => {
                format!("{} / {}", s.workers, snap.auto_capacity.max(snap.capacity))
            }
            Setting::Sound => toggle(s.sound).into(),
            Setting::Compact => toggle(s.compact).into(),
            Setting::Motion => toggle(s.reduce_motion).into(),
            Setting::History => toggle(s.keep_history).into(),
            Setting::Pause => toggle(snap.paused).into(),
            Setting::Host => "view".into(),
            Setting::Save => "unlock".into(),
            Setting::Retry => "retry".into(),
            Setting::Shutdown => "review".into(),
        };
        vt.pair(
            first + n,
            &format!("   {}", option.label()),
            &format!("[ {value} ]"),
            TEXT,
        );
        if i == ui.setting {
            vt.select(first + n);
        }
    }
    let hint = match options.get(ui.setting) {
        Some(Setting::Workers | Setting::Pause) => {
            "Excess workers finish their active jobs before stopping."
        }
        Some(Setting::History) => "Retain job summaries, never logs. Save defaults to persist.",
        Some(Setting::Save) => "Write defaults to the encrypted USB profile after unlocking.",
        Some(Setting::Shutdown) => "Stop new work, wait for running jobs, then power off.",
        Some(Setting::Retry) => "Retry the connection to GitHub.",
        Some(Setting::Host) => "Inspect CPU, memory, storage and network.",
        _ => "Changes apply immediately to this session.",
    };
    vt.line(bottom, hint, KEY);
    if bottom + 1 < vt.end {
        vt.field(bottom + 1, "Limit", &name(&snap.limit_reason, vt.w));
        vt.field(
            bottom + 2,
            "Capacity",
            &format!(
                "{} worker slots / {} listed",
                snap.capacity,
                snap.workers.len()
            ),
        );
    }
}

pub fn host(vt: &mut Console<'_>, ui: &Ui) {
    let snap = &ui.snapshot;
    let s = &snap.system;
    let y = vt.top;
    vt.pair(
        y,
        "SYSTEM & NETWORK",
        &format!("Uptime {}", duration(s.uptime_secs)),
        KEY,
    );
    let mut fields = [
        (
            "CPU",
            format!("{} of {} CPUs", percent(s.cpu_pct), s.effective_cpus),
        ),
        (
            "RAM",
            format!(
                "{} free / {}",
                bytes(Some(s.available_bytes)),
                bytes(Some(s.memory_bytes))
            ),
        ),
        (
            "Scratch",
            format!(
                "{} free / {}",
                bytes(Some(s.scratch_free_bytes)),
                bytes(Some(s.scratch_bytes))
            ),
        ),
        ("Interface", name(&s.interface, vt.w)),
        ("Address", name(&s.address, vt.w)),
        ("Gateway", name(&s.gateway, vt.w)),
        (
            "Network",
            format!("{} down / {} up", speed(s.rx_bps), speed(s.tx_bps)),
        ),
        ("Processor", name(&s.model, vt.w)),
        ("Toolkits", list(&snap.tools, vt.w)),
        ("Labels", list(&snap.labels, vt.w)),
        ("Boot ID", name(&snap.boot_id, vt.w)),
    ];
    if vt.w < 58 {
        fields[6].1 = format!("D {} U {}", speed(s.rx_bps), speed(s.tx_bps));
    }
    for (n, (key, value)) in fields.iter().enumerate() {
        vt.field(y + 1 + n, key, value);
    }
    if y + 13 < vt.end {
        vt.field(y + 12, "Pressure", toggle(s.memory_pressure));
        vt.field(
            y + 13,
            "History",
            if snap.settings.keep_history {
                "Keep on USB"
            } else {
                "This boot"
            },
        );
    }
}

pub fn save(vt: &mut Console<'_>, ui: &Ui) {
    let y = vt.top;
    vt.line(y, "SAVE DEFAULTS", KEY);
    if ui.snapshot.detached {
        vt.line(y + 2, "USB detached / session only", BAD);
        return;
    }
    vt.line(y + 2, "Unlock the encrypted USB profile.", TEXT);
    vt.field(y + 3, "Passphrase", &"*".repeat(ui.mask_len.min(32)));
    vt.line(y + 5, "Keep the drive connected.", KEY);
}

pub fn shutdown(vt: &mut Console<'_>, ui: &Ui) {
    let y = vt.top;
    vt.line(y, "DRAIN AND POWER OFF?", KEY);
    vt.line(y + 1, "Stop accepting new jobs.", TEXT);
    vt.line(y + 2, "Wait for active jobs, then shut down.", TEXT);
    vt.line(y + 4, "   Cancel", TEXT);
    vt.line(y + 5, "   Drain and power off", TEXT);
    vt.select(y + 4 + usize::from(ui.shutdown_confirm));
}
