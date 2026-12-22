# runfob project review

This directory preserves the technical proposal and design decisions. Its VitePress site stays separate from the public product website and user documentation.

## Launch decision

The review assumed a private development repository followed by public GitHub Releases. The archived pages show the decisions as they stood at each approval. See the [published release](https://github.com/sandwichfarm/runfob/releases) and [verification report](../tests/verification.md) for what shipped. Runner registration still requires a separate credential for a trusted private repository or restricted runner group.

## Explore the designs

The [interface PDF](site/public/interface-review.pdf) shows the CLI, boot modes, desktop, safe graphics, website and guides. The [first interactive design round](artifacts/step-7-site.zip) also includes the original proposal and the name comparison. Extract the archive and follow START-HERE.txt. No access to GitHub or storage devices is required.

The setup demo starts on the toolkit screen. Use **Edit** to go back to host checks. Select a worker in the live demo, try **S** for settings or **P** to pause intake, then choose **Finish demo jobs**. Use **Reset preview** to restore the initial state.

[The approved second interactive design round](artifacts/step-7-r2-site.zip) adds **Runs**. Select the failed integration job, choose **Run tests**, then **Peak memory** and **Compare**. The earlier boot is a fictional example of saved history. On the website preview, **Plan USB** passes only the selected tools, delivery and worker limit into setup.

## Read the approved snapshot

Open [technical-review.pdf](site/public/technical-review.pdf) to read the proposal. [The step 5 archive](artifacts/step-5-site.zip) also preserves the original 12-page interactive build, including the capacity calculator. Verify the archive from this directory.

```sh
(cd artifacts && shasum -a 256 -c SHA256SUMS)
```

Extract the archive and follow its START-HERE.txt instructions. The original build shows the review status as it appeared before approval.

## Rebuild the current review

Use Node.js and npm in this directory.

```sh
npm ci
npm run build
npm run preview
```

Open [the local overview](http://127.0.0.1:4173/), [the name comparison](http://127.0.0.1:4173/brand.html) or [the interactive mockups](http://127.0.0.1:4173/mockups.html). The preview listens on the loopback interface. Set PORT to use another port.

## Verify the site

```sh
npx playwright install chromium webkit
npm test
npm run export
```

The checks start their own local server and cover internal links, overflow, the calculator, keyboard input, simulated gamepad navigation, drive confirmation, RAM boot, worker draining, mark variants and automated accessibility scans. To test an existing preview, set BASE to its origin. Use Python 3 and curl to run the optional external reference check with `python3 qa/links.py`. Some publishers block automated requests. Check those links in a browser before treating them as broken.

To test the extracted second round, install Firefox with `npx playwright install firefox` and run `node qa/offline.mjs /path/to/extracted/site`. The test blocks all external browser requests.

PDF exports land in `qa/` so generating a new copy cannot overwrite an accepted snapshot. On macOS, `swift qa/inspect.swift qa/brand-review.pdf` produces a contact sheet for inspection.

## Design evidence

- The [brand review](site/public/brand-review.pdf) presents all three candidates.
- The [registry record](evidence/2026-12-21-names.json) and [search notes](evidence/naming.md) document what the name checks covered.
- The [concept study](site/public/brand/concepts.png) was generated with the built-in ImageGen tool using [this prompt](site/public/brand/concept-prompt.txt). The scalable marks are separate SVG drawings.
- The [orange USB illustration](site/public/runfob/drive.png) depicts the brand concept. It was generated with [this prompt](evidence/drive-prompt.txt). Users supply their own USB drive.
- Results in `artifacts/` describe the review site. The proposed OS and runner tests have their own acceptance criteria in [Tests and releases](site/verification.md).
