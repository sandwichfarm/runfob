---
description: "Look up runfob setup and planning flags, toolkit names, worker limits, keyboard layouts, release files and network access."
keywords: "CLI reference flags commands setup plan devices plain NO_COLOR release directory targets libraries runtimes network access HTTPS port 443 toolkits"
---

# CLI and toolkits

Run `runfob --help` for the commands in your installed build. Use `runfob setup --help` to confirm its setup options before reusing a saved plan.

## Commands

| Command | Use |
| --- | --- |
| `runfob setup` | Open the interactive wizard. Running `runfob` alone does the same. Select a USB or write to a new image file. |
| `runfob plan` | Preview nonsecret choices offline. Add `--release-dir` to calculate sizes from a signed release. |
| `runfob devices` | Inspect potential USB targets. |
| `runfob image` | Write an image to a new regular file from a sealed profile and matching signed local assets. |
| `runfob --version` | Print the installed CLI version. |

## Planning flags

Use these flags with `setup` or `plan`. For example, a small shell job can skip the optional tools.

```sh
runfob plan --tools none --delivery preload --workers 1
```

| Flag | Values |
| --- | --- |
| `--tools` | Comma-separated `node`, `python`, `rust` and `native`, or `none`. |
| `--delivery` | `preload` stores the worker and selected tools on the USB. `download` fetches them at boot. |
| `--workers` | `auto` or a ceiling from `1` to `16`. A ceiling does not reserve capacity. |
| `--release-dir` | Directory of signed local release files matching the CLI version. |

The browser planner offers automatic capacity or a ceiling of one, two or four workers. The terminal supports the full range. Use `--plain` for numbered menus without color or cursor movement. The `NO_COLOR` environment variable also selects this mode.

## Planning API

Compare all 128 [browser plans](https://runfob.sandwich.farm/api/v1/plans.json) offline with one download. This read-only endpoint needs no account or query parameters. It includes the release version, toolkit versions, byte counts and a suggested setup command for each choice.

This example uses [jq](https://jqlang.org/) to compare preloading Node.js and Python with downloading them at boot.

```sh
curl -fsSL https://runfob.sandwich.farm/api/v1/plans.json |
  jq '.plans[] | select(.tools == ["node","python"] and .workers == "auto") |
      {delivery, onUsbBytes, downloadPerBootBytes}'
```

`onUsbBytes` is the minimum drive capacity. `downloadPerBootBytes` covers the worker and optional tools. A local preview without a release manifest returns `null` for unknown sizes. Use the [OpenAPI description](https://runfob.sandwich.farm/api/openapi.json) for the response schema.

Review the command before running it. The CLI verifies the release and asks for confirmation before writing. Keep credentials and passphrases in the local wizard.

## Runner labels

The base labels are `self-hosted`, `Linux`, `X64` and `runfob`. Add up to 32 custom labels in setup. Use 1 to 64 ASCII letters, digits or the characters `.`, `_`, `-` and `+`. Keep labels unique regardless of case. The [test workflow](./first-job.md) adds one custom label to route a job to this PC.

## Toolkit choices

The worker image is required. Choose any subset of the four optional tools for `--tools`. Before adding a toolkit label to `runs-on`, check it on the registered worker in GitHub.

<!-- toolkit-catalog -->

A workflow may need additional libraries or access to a package registry. Test the job with the same tool choices before routing a larger queue.

## Write an image file

Use this advanced path only if you already have a sealed 16 MiB profile and a matching release directory. The toolkit list and delivery mode must match the profile. A new output file protects an existing image from accidental replacement.

```sh
runfob image --vault profile.bin --release-dir release --output runfob.img --tools node,native --delivery preload
```

The command takes no worker override or private download option. Treat the image as a copy of the drive. It contains the encrypted credential profile.

## Network access

- The setup computer needs access to GitHub for credentials and release assets. A local set of image files can avoid downloading those files again.
- The live PC needs an address, a route, DNS, a correct clock and outbound HTTPS on TCP port 443. See [GitHub’s runner network requirements](https://docs.github.com/en/actions/reference/runners/self-hosted-runners) for the current hostnames and redirects.
- Allow the repositories, package registries and download hosts required by your own jobs. Preloading toolkits does not make GitHub Actions work offline.

## Private release assets

For an authorized private build, the installer can use an authenticated GitHub CLI when its environment contains `RUNFOB_USE_GH=1`. That applies to fetching the setup binary.

To fetch the private image assets, run `runfob --private-release setup` and follow the hidden prompt. Use a separate fine-grained token with **Contents → Read-only** on the release repository. Keep the runner credential scoped to the job target. Enter neither token on the command line.
