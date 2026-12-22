---
description: "Restrict an organization runner group to selected private repositories and authorize runfob to register workers in that group."
keywords: "self-hosted runners organization org group permissions restricted access selected repositories policy"
---

# Share an organization runner

Use a runner group only when every selected repository can safely share a machine and its network. If the repositories have different trust requirements, prepare separate runners.

## Restrict the group first

1. Ask an organization owner to open **Settings → Actions → Runner groups** and [create or edit a group](https://docs.github.com/en/actions/how-tos/manage-runners/self-hosted-runners/manage-access).
2. Set repository access to **Selected repositories**. Select only reviewed private repositories. Keep public repository access disabled. Check the entire list, including any existing entries.
3. Check any workflow restrictions. A permitted repository still needs a permitted workflow. If you cannot narrow access to this set, [choose one repository](./connect.md) instead.

## Authorize the organization

Create a dedicated App installed on the organization, or a fine-grained token for that resource owner. Follow the [credential steps](./connect.md#choose-a-credential) with **Self-hosted runners → Read and write** under organization permissions. This replaces the repository Administration grant for registering a runner.

For [verified history](./history.md), **Actions → Read-only** applies separately to each repository whose results you want to see. Confirm any pending organization approval before setup.

## Verify the route

Choose the organization in setup and select the restricted group. A label helps jobs find a suitable runner. Group access controls which repositories may use it.

After boot, look for the worker under **Organization settings → Actions → Runners**. Confirm its group and labels. From one of the selected private repositories, [run the manual test](./first-job.md) and check which runner accepted it.
