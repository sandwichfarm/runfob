#[cfg(unix)]
fn main() -> anyhow::Result<()> {
    runfob_console::run(&std::env::args_os().skip(1).collect::<Vec<_>>())
}

#[cfg(not(unix))]
fn main() -> anyhow::Result<()> {
    anyhow::bail!("The live console runs on Linux. Use the runfob setup CLI on this computer.")
}
