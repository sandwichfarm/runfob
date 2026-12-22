mod fleet;
mod history;
#[cfg(unix)]
mod ipc;
#[cfg(unix)]
mod operations;
#[cfg(unix)]
mod runtime;
#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("__broker")) {
        return runfob_broker::serve();
    }
    anyhow::ensure!(
        cfg!(target_os = "linux"),
        "Boot runfob on a supported UEFI PC"
    );
    runtime::run()
}
#[cfg(not(unix))]
fn main() {
    eprintln!("Boot runfob on a supported UEFI PC");
    std::process::exit(1)
}
