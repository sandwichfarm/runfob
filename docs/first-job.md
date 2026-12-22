---
description: "Run a small manual GitHub Actions job, match the runner in its log to the spare PC and confirm that a fresh worker replaces it."
keywords: "first test job YAML runs-on labels workflow dispatch manual hello world queue"
---

# Run a test job

[Boot and unlock the drive](./boot.md). Wait for an idle worker, then open the private repository’s **Settings → Actions → Runners**. Confirm the worker name and labels before starting the job.

## Match the labels

This example uses `orchard` as the routing label chosen during setup. Replace it with your own label. GitHub requires [all the listed labels](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/use-in-a-workflow) on one eligible runner. Give the PC a unique label if several runners could take the job.

Save the workflow as `.github/workflows/check-runfob.yml` on the repository’s default branch. The test only prints a line of text. It needs no checkout, secrets or extra toolkit.

```yaml
name: Check runfob
on: workflow_dispatch
permissions: {}

jobs:
  check:
    runs-on: [self-hosted, Linux, X64, runfob, orchard]
    timeout-minutes: 2
    steps:
      - name: Check the worker
        run: echo "Hello from runfob"
```

## Confirm the result

1. In the repository’s **Actions** tab, choose **Check runfob → Run workflow** and select the default branch. [Manual dispatch](https://docs.github.com/en/actions/how-tos/manage-workflow-runs/manually-run-a-workflow) requires write access.
2. Open the **check** job. In the setup step, compare the runner name with the worker you saw on the PC. A short job can finish before you see a busy worker.
3. Expand **Check the worker** and find `Hello from runfob`. Verify that GitHub marks the job successful.
4. Check for a fresh idle worker with a new runner identity. Open [run history](./history.md) to review elapsed time and any available resource samples.

If the job stays queued, [compare the labels and group policy](./troubleshooting.md#job-stuck-in-queue) before changing the worker limit.
