use crate::{
    args::{worker_label, workers},
    artifacts::{bundles, bytes, size, sizes},
    identity::release_token,
    ui::{Kind, Ui, clean},
};
use anyhow::Result;
use runfob_core::{Delivery, Profile, Secret, TOOLS, Wifi};
use runfob_release::Release;

pub(crate) fn configure_tools(
    ui: &mut dyn Ui,
    release: &Release,
    profile: &mut Profile,
) -> Result<()> {
    ui.show(Kind::Step, "03 / 08   Choose toolkits")?;
    let worker = release.component("worker")?;
    ui.show(
        Kind::Info,
        &format!(
            "The base includes Git, Bash, curl, certificates, Python 3 and Actions runner {}.",
            worker.version
        ),
    )?;
    let mut items = vec![];
    let mut initial = vec![];
    for (i, id) in TOOLS.into_iter().enumerate() {
        let c = release.component(id)?;
        let name = [
            "Node.js · npm pnpm Yarn",
            "Python · pip venv uv",
            "Rust · Cargo rustfmt clippy",
            "Native · GCC Make CMake pkg-config",
        ][i];
        items.push(format!(
            "{name:<34} {:<9} {:>10}   {}",
            c.version,
            size(c.bytes),
            c.label
        ));
        if profile.tools.iter().any(|t| t == id) {
            initial.push(i);
        }
    }
    let choices = ui.multiple("Toolkits · version · size · runner label", &items, &initial)?;
    profile.tools = choices.into_iter().map(|i| TOOLS[i].to_owned()).collect();
    Ok(())
}

pub(crate) fn configure_delivery(
    ui: &mut dyn Ui,
    release: &Release,
    profile: &mut Profile,
    private: bool,
    token: &mut Option<Secret>,
) -> Result<()> {
    ui.show(Kind::Step, "04 / 08   Place the runner and tools")?;
    let preload = bytes(release, &bundles(&profile.tools, Delivery::Preload))?;
    let base = bytes(release, &bundles(&profile.tools, Delivery::Download))?;
    let choices = [
        format!("Preload on USB · {} now · no boot download", size(preload)),
        format!(
            "Download at boot · {} now · {} per boot",
            size(base),
            size(preload - base)
        ),
    ];
    let initial = usize::from(profile.delivery == Delivery::Download);
    let at_boot = ui.choose("How should workers load their tools?", &choices, initial)? == 1;
    profile.delivery = if at_boot {
        Delivery::Download
    } else {
        Delivery::Preload
    };
    ui.show(
        Kind::Info,
        &sizes(release, &profile.tools, profile.delivery)?,
    )?;
    ui.show(
        Kind::Info,
        "Choose USB or RAM boot independently at startup. Both need GitHub connectivity.",
    )?;
    if at_boot && private && token.is_none() {
        *token = Some(release_token(ui, &profile.credential)?);
    }
    if at_boot && !private {
        ui.show(
            Kind::Info,
            "The release must be public at boot. Use --private-release for private downloads.",
        )?;
    }
    profile.download_token = if at_boot { token.clone() } else { None };
    Ok(())
}

pub(crate) fn defaults_summary(profile: &Profile) -> String {
    let settings = &profile.settings;
    let network = if profile.wifi.is_some() {
        "Saved Wi-Fi"
    } else {
        "Wired DHCP"
    };
    let labels = if profile.labels.is_empty() {
        "none".into()
    } else {
        profile.labels.join(", ")
    };
    let mut options = vec![if settings.sound { "sound on" } else { "muted" }];
    if settings.compact {
        options.push("compact");
    }
    if settings.reduce_motion {
        options.push("reduced motion");
    }
    if settings.keep_history {
        options.push("save history");
    }
    format!(
        "{network} · keyboard {} · workers {} · {}\nExtra labels  {}",
        profile.keyboard,
        worker_label(settings.workers),
        options.join(", "),
        clean(&labels)
    )
}

fn wifi(ui: &mut dyn Ui, profile: &mut Profile) -> Result<()> {
    let selected = ui.choose(
        "Network after unlock",
        &["Wired DHCP".into(), "Save Wi-Fi".into()],
        usize::from(profile.wifi.is_some()),
    )?;
    profile.wifi = if selected == 1 {
        let ssid = ui.input("Wi-Fi network name", "")?;
        let wifi = Wifi {
            ssid,
            password: ui.secret("Wi-Fi password")?,
        };
        if let Err(e) = wifi.validate() {
            return ui.show(Kind::Warning, &e.to_string());
        }
        Some(wifi)
    } else {
        None
    };
    Ok(())
}

pub(crate) fn defaults(ui: &mut dyn Ui, profile: &mut Profile) -> Result<()> {
    ui.show(Kind::Step, "05 / 08   Set boot defaults")?;
    loop {
        ui.show(Kind::Info, &defaults_summary(profile))?;
        let choice = ui.choose(
            "Boot defaults",
            &[
                "Keep these settings".into(),
                "Network".into(),
                "Keyboard".into(),
                "Extra runner labels".into(),
                "Worker ceiling".into(),
                "Display, sound and history".into(),
            ],
            0,
        )?;
        match choice {
            0 => return Ok(()),
            1 => wifi(ui, profile)?,
            2 => {
                let layouts = ["us", "de", "hu"];
                let current = layouts
                    .iter()
                    .position(|v| *v == profile.keyboard)
                    .unwrap_or_default();
                let layout = ui.choose(
                    "Keyboard after unlock",
                    &["English (US)".into(), "German".into(), "Hungarian".into()],
                    current,
                )?;
                profile.keyboard = layouts[layout].into();
            }
            3 => {
                let labels = ui.input("Extra labels separated by commas, or none", "")?;
                let values = if labels.is_empty() || labels == "none" {
                    vec![]
                } else {
                    labels.split(',').map(|s| s.trim().to_owned()).collect()
                };
                match runfob_core::validate_labels(&values) {
                    Ok(()) => profile.labels = values,
                    Err(e) => ui.show(Kind::Warning, &e.to_string())?,
                }
            }
            4 => {
                let ceiling = ui.input(
                    "Worker ceiling (auto or 1–16)",
                    &worker_label(profile.settings.workers),
                )?;
                match workers(&ceiling) {
                    Ok(value) => profile.settings.workers = value,
                    Err(message) => ui.show(Kind::Warning, &message)?,
                }
            }
            _ => {
                let settings = &mut profile.settings;
                let values = [
                    settings.sound,
                    settings.compact,
                    settings.reduce_motion,
                    settings.keep_history,
                ];
                let initial = (0..values.len()).filter(|&i| values[i]).collect::<Vec<_>>();
                let choices = ui.multiple(
                    "Console preferences",
                    &[
                        "Enable sound".into(),
                        "Compact layout".into(),
                        "Reduce motion".into(),
                        "Keep recent job history on this drive".into(),
                    ],
                    &initial,
                )?;
                settings.sound = choices.contains(&0);
                settings.compact = choices.contains(&1);
                settings.reduce_motion = choices.contains(&2);
                settings.keep_history = choices.contains(&3);
            }
        }
    }
}
