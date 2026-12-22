---
description: "Find a previous job, compare duration and resource use, and decide whether to save encrypted summaries across boots."
keywords: "run history runs job comparison performance metrics elapsed timing steps logs outcomes actions read permission unknown encrypted summaries retention"
---

# Run history

Press <kbd>R</kbd> on the live dashboard to open **Runs**. By default, runfob keeps history in RAM for this boot. A restart clears that local history.

## Find a slow job

1. Press <kbd>W</kbd> to cycle through workers and <kbd>T</kbd> to choose this boot, saved boots or both. Left and right filter the rows by outcome. The summary still counts every outcome for the selected worker and boot period.
2. Press <kbd>O</kbd> to sort by newest, longest or highest peak memory. <kbd>C</kbd> switches the trend between duration and peak memory. Select a run with the arrow keys and press <kbd>Enter</kbd>.
3. Use up and down to select a step, if step timings are available. Left and right switch the graph between CPU, memory, received traffic and sent traffic.
4. In the report, press <kbd>C</kbd> to compare with the previous matching job on the same Git branch or tag. Compare elapsed time and resource use. If a slow step used little CPU, check the log in GitHub for a dependency download or a wait.

In the text console a question mark in a graph means a missing sample. A short job can finish between samples. Press <kbd>Esc</kbd> to return to the list.

## Read the summary

The pass rate divides passing jobs by all finished jobs in the selected boot period and worker set. A job with an unknown outcome still counts toward the total. For example, two passes and two unknown results show a 50% pass rate even with no verified failures.

The median describes the middle duration. The total adds up job durations, so it can exceed the PC’s uptime when several workers run together.

## Why a result can be unknown

The host can measure elapsed time locally. To verify the outcome and step timings, it needs **Actions → Read-only** on the repository and a matching job from [GitHub’s workflow jobs API](https://docs.github.com/en/rest/actions/workflow-jobs).

If the API is unavailable or the identity is ambiguous, check the run in GitHub. A worker exiting normally does not establish that its job passed. Grant extra access only if you need those details on the PC.

## Keep summaries across boots

With a writable USB still attached, enable **Keep run history on USB** in [Settings](./settings.md). Choose **Save defaults** and enter the boot passphrase. The encrypted profile can then include job identifiers, outcomes, timings and resource summaries. Run history excludes raw logs and job environments.

After the USB detaches in memory mode, new records stay in RAM. GitHub keeps its own workflow records under the repository’s retention policy. Local changes do not delete those records.
