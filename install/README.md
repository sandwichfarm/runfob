# Release installers

Generate both endpoints from the same five CLI files that will be attached to the GitHub release. The version is the release tag without the leading v. The files must sit directly in the assets directory. Their names are listed in [the generator](generate.py).

~~~sh
python3 install/generate.py --version 0.1.0 --assets dist/release --out dist/site
~~~

Serve the resulting `get` and `ps` files as plain text over HTTPS. Preserve the final blank line in `ps`. PowerShell reads it to finish the script block in a [piped session](https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.core/about/about_pwsh). Keep these routes out of HTML fallback rewrites and minification.

Each script trusts its own origin and checks the downloaded CLI against a SHA-256 digest embedded at build time. An attacker able to replace the installer could also replace the digest. Verify release inputs independently and protect the deployment workflow.

## Test locally

Run from the repository root with Python 3.9 or newer. The fixtures use temporary install locations and simulated downloads. Run the same suite on macOS, Linux and Windows x64. The Windows tests require PowerShell 7.

~~~sh
python3 -B -m unittest discover -s install -p 'test_*.py' -v
shellcheck -s sh install/get.sh.in
~~~

For an authorized private release test, set `RUNFOB_USE_GH=1` for the installer process and use an authenticated GitHub CLI. This selects [gh release download](https://cli.github.com/manual/gh_release_download) for the exact tag and asset. Authentication failure stops the installer. Keep tokens out of commands and scripts.

## Paths and startup

- macOS and Linux use `$HOME/.local/bin/runfob`. With a terminal, setup reads from standard input or the controlling terminal after a pipe. Redirected output leaves setup for later.
- Windows x64 uses `$env:LOCALAPPDATA\runfob\runfob.exe`. The piped command prints the setup command because its input is redirected.
- The installer prints a session-local PATH suggestion. It leaves shell profiles unchanged. An identical verified binary is reused. A replacement is verified in a private directory on the same filesystem before it takes the installed file’s place.
