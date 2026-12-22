mod fleet;
mod history;
#[cfg(unix)]
mod ipc;
#[cfg(unix)]
mod operations;
#[cfg(unix)]
mod runtime;

#[cfg(unix)]
fn dispatch(
    mut args: impl Iterator<Item = std::ffi::OsString>,
    supported: bool,
    host: fn() -> anyhow::Result<()>,
    broker: fn() -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    // The host is a service, not an interactive setup command. Never silently
    // start a supervisor in response to a malformed private invocation.
    match (args.next(), args.next()) {
        (Some(arg), None) if arg == "__broker" => broker(),
        (None, None) if supported => host(),
        (None, None) => anyhow::bail!("Boot runfob on a supported UEFI PC"),
        _ => anyhow::bail!("Unexpected arguments to runfob-host"),
    }
}

#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    dispatch(
        std::env::args_os().skip(1),
        cfg!(target_os = "linux"),
        runtime::run,
        runfob_broker::serve,
    )
}

#[cfg(not(unix))]
fn main() {
    eprintln!("Boot runfob on a supported UEFI PC");
    std::process::exit(1)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn only_exact_service_invocations_are_accepted() {
        let run = |args: &[&str], supported| {
            dispatch(
                args.iter().map(OsString::from),
                supported,
                || anyhow::bail!("host"),
                || anyhow::bail!("broker"),
            )
            .unwrap_err()
            .to_string()
        };
        assert_eq!(run(&[], true), "host");
        assert_eq!(run(&["__broker"], true), "broker");
        assert!(run(&[], false).contains("UEFI"));
        assert!(run(&["__broker", "extra"], true).contains("Unexpected"));
        assert!(run(&["--help"], true).contains("Unexpected"));
        // Test binaries have no boot disk and cannot start real hardware services.
        assert!(main().is_err());
    }
}
