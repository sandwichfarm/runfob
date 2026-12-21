# Setup and live controls

A person preparing the USB needs to know which disk they are about to erase. A person looking across a room at a booted machine needs to know whether it can take a job. Give each task its own interface. Keep the runner supervisor independent of both.

## The setup wizard

Use [clap](https://docs.rs/clap/latest/clap/) for commands and [cliclack](https://docs.rs/cliclack/latest/cliclack/) for an inline Rust wizard. The [skills add source](https://github.com/vercel-labs/skills/blob/fbf1a44bbc4ba991ba6efdba08580f82dbbb8c75/src/commands/add/add.ts) uses searchable selection and checks for an interactive terminal. Cliclack has a customizable theme, password prompts, a [filterable multiselect](https://docs.rs/cliclack/latest/cliclack/struct.MultiSelect.html), progress bars and cancellation. A full-screen custom wizard would require more work to preserve a readable transcript after exit.

1. Check prerequisites and discover eligible drives without writing. Show blockers before asking for credentials.
2. Choose a repository or organization. Explain the required permission beside the masked credential prompt. Test scope early and report the specific check that failed. Exclude secrets from arguments, previews and diagnostics.
3. Choose toolkits and see their sizes. Show USB space, network transfer at boot and RAM requirements for each delivery option. Keep this choice independent of boot mode.
4. Offer optional Wi-Fi and labels, then create and confirm the unlock passphrase. Explain which keyboard layout will be active at boot.
5. Choose the drive by model, size and stable identifier. Never preselect a disk to erase. Show a redacted review with an edit option. Require a deliberate confirmation tied to that drive, then recheck its identity immediately before opening it for writing.
6. Show download, verification, write, read-back and safe removal separately. If interrupted after writing starts, mark the drive incomplete and explain how to retry.

A piped installer should finish by printing the command to start setup. Use [IsTerminal](https://doc.rust-lang.org/std/io/trait.IsTerminal.html) before prompts, honor [NO_COLOR](https://no-color.org/) and offer plain output. A noninteractive planning command can report requirements without touching a disk. Missing input must never authorize a write.

## A dashboard that survives graphics failures

| Path | Recommendation | Cost or limitation |
| --- | --- | --- |
| Standard USB and RAM boots | Draw a high-contrast software GUI with [tiny-skia](https://docs.rs/tiny-skia/latest/tiny_skia/struct.Pixmap.html) and a bundled font via [fontdue](https://docs.rs/fontdue/latest/fontdue/). Present on a supported [Linux framebuffer](https://docs.kernel.org/fb/api.html). | Probe dimensions, stride, offsets and color channels. Skip unsupported formats. Manage [VT graphics mode](https://man7.org/linux/man-pages/man2/KDSETMODE.2const.html) and restore text on exit, crash or display failure. Some systems lack a usable framebuffer. |
| Safe graphics and fallback | Use [Ratatui](https://ratatui.rs/concepts/backends/) with [Crossterm](https://docs.rs/crossterm/latest/crossterm/event/index.html) on the virtual console. The safe boot entry also requests [nomodeset](https://docs.kernel.org/admin-guide/kernel-parameters.html). | Firmware display support varies. The [Linux console](https://man7.org/linux/man-pages/man4/console_codes.4.html) reduces extended colors and has a limited font. Use ASCII labels, simple bars, explicit focus and 8 base colors. |
| Alternative native graphics | [Slint LinuxKMS](https://docs.slint.dev/latest/docs/slint/guide/backends-and-renderers/backend_linuxkms/) supports software rendering without a desktop compositor. | Weigh device access, seat handling, dependencies and [licensing](https://slint.dev/pricing) before choosing it. |

Keep both views on one Rust state model. A dedicated display process receives bounded, sanitized snapshots through a private [Unix socket](https://man7.org/linux/man-pages/man7/unix.7.html). The supervisor checks peer identity and validates each command. A failed display must leave jobs running. A separate recovery path restores the VT after a hard crash. Never grant workflow accounts display, input, audio or control socket access.

### What the operator sees

- Show ready, busy and draining worker counts, current capacity and its limiting resource. Include boot mode, network state, CPU use, available memory and upload/download rates. Keep the selected worker stable as other workers finish.
- Opening a worker shows its state, elapsed time, resource use and available job metadata. Strip control characters and bound [untrusted text](https://docs.github.com/en/actions/concepts/security/script-injections). Avoid raw logs. A missing sample displays as unavailable. If using [runner hooks](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/run-scripts), treat them as progress hints. The completion hook precedes actual job completion.
- Settings show effective values and whether changes apply now, after jobs finish or after reboot. Lowering a cap drains excess workers. Never kill a running job on a slider change. Keep session changes separate from saving to the encrypted device. Report save failures visibly.

### Run history

Press **R** to open completed jobs on this host. One row represents one job executed by a worker. A workflow with several matrix jobs can appear on multiple rows. Filter by outcome, worker and boot session. Show the median duration, time spent on workers, pass rate and result counts. Count canceled and unverified jobs separately. Keep the denominator visible.

Select a job for its steps, CPU average, peak memory and bytes transferred. Selecting a step narrows the graph to that time range. Compare the same job on the same ref against its previous execution. Label plots that align by percentage of duration. Show gaps where no measurements exist.

The host can measure local usage and elapsed time. With optional [Actions read permission](https://docs.github.com/en/rest/actions/workflow-jobs#list-jobs-for-a-workflow-run-attempt), match the repository, run attempt and unique runner identity to an actual job before showing GitHub step timings and conclusions. Display *Unknown* if verification fails. A zero exit from the listener cannot establish job success.

Keep this boot’s bounded history in RAM by default. Allow an explicit opt-in to retain encrypted summaries across boots on an attached USB. Do not retain logs, event payloads, job environments or credentials in history. Keep new history in memory after detachment. The review fixture includes a previously saved session so both periods can be compared.

### Input and sound

Map arrows and D-pad to focus, Enter and the south button to open, Esc and east to go back, and a settings shortcut and Start to settings. Show the active input hints. Accept presses once, repeat only navigation, and reset held inputs on disconnect. Keep passphrase entry on the keyboard.

Use [gilrs](https://docs.rs/gilrs/latest/gilrs/) for controller hotplug and mappings, with access limited to controller devices. Linux needs libudev at build time and permissions for controller event nodes. Test both button and hat-axis [D-pads](https://docs.kernel.org/input/gamepad.html). Keep Crossterm polling and reading on one thread. Use short, optional [ALSA playback](https://docs.rs/alsa/latest/alsa/pcm/) cues off the render path. Default to muted. If playback fails, keep the controls responsive and show a visual cue.

### Data and rendering budget

Start with one sample per second, a one-minute rolling history and immediate redraws on input or state changes. Measure overhead on the booted image. [Ratatui writes changed cells](https://docs.rs/ratatui/latest/ratatui/struct.Terminal.html). Cache rasterized glyphs and redraw only changed GUI regions.

Read CPU counter deltas and MemAvailable from [procfs](https://docs.kernel.org/filesystems/proc.html). Derive rates from elapsed monotonic time and [byte counters](https://docs.kernel.org/networking/statistics.html) for the active uplink. Avoid double-counting bridges and virtual NICs. Rebaseline on an interface change or counter reset. Read per-worker CPU time, memory and block I/O from [cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html) where available. Never infer a job's status from CPU activity.

## Acceptance checks

Test focus and command transitions with keyboard and gamepad event traces. Compare GUI PNGs and [Ratatui snapshots](https://ratatui.rs/recipes/testing/snapshots/) at compact and wide sizes, including 80 × 24. Run compiled binaries in a pseudo-terminal to verify cancellation, resizing, secret handling and terminal restoration. Boot normal and safe paths in QEMU. Check controller hotplug, audio failure, graphics recovery and display scaling on physical machines. Generate the README header from the actual GUI with a clearly identified fixture or a redacted live session.
