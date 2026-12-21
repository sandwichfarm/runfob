# The first job is the guide

A reader should be able to decide whether their PC and workflow qualify, prepare a drive and see a successful job in GitHub. Give failures a short path back to a working machine. Keep each fact in one place so a new runner version cannot leave old instructions behind.

## Three ways in

| Surface | Reader’s question | What to show |
| --- | --- | --- |
| Astro home page | Can I use this spare computer? | One clear sentence, supported boot target, a shell-specific installer with copy control, docs and GitHub. Add the post once it exists. |
| Repository README | What will I be running? | A graphical header from the actual live interface, trust boundary, prerequisites, first boot, minimal workflow, real status badges and links to deeper guides. |
| VitePress documentation | How do I set it up and keep it working? | One happy path, task-specific guides, searchable reference and recovery by symptom. |

Generate supported platforms, tool versions, labels, download sizes and installer commands from the tested release manifest. Check that the README, homepage and docs agree. Use the approved name, colors, type and iconography across all three. Give every screenshot a text alternative and label fixture data.

## Documentation map

1. **Start here.** Explain setup versus boot machines, what the write erases, what encryption covers, USB boot prerequisites and the trusted-workflow restriction. Include an example of a compatible workflow and one that requires Docker.
2. **Connect GitHub.** Separate organization and repository guides. Walk through creating a dedicated App or an expiring fine-grained token. Explain runner groups, access checks, key rotation and lost-drive response.
3. **Prepare the USB.** Show the command for each shell, then the actual screens for toolkit selection, preload or download, Wi-Fi, keyboard layout, passphrase and disk confirmation. Explain an interrupted write and read-back failure.
4. **Run a first job.** Select USB boot, unlock, wait for an idle worker and find its matching label in GitHub. Run a small manual workflow. Confirm the job was assigned to this PC and the replacement worker has a new identity.
5. **Operate the machine.** Compare boot choices, explain the removal indicator, limits, labels, job details, network rates, controller shortcuts, sound and which settings persist. Include pause, drain, shutdown, update and rollback.
6. **Diagnose a problem.** Organize by what the operator can see. Cover a missing boot entry, blank screen, failed unlock, missing adapter, clock error, GitHub refusal, stalled queue, insufficient memory and cleanup failure. Each page ends with a safe next action and how to confirm recovery.
7. **Reference and security.** Publish CLI flags, settings, tested hardware, toolkit manifest, network requirements, supported workflow features, data lifetimes, release signatures, software bills of materials and a reporting route that actually exists.

## Website checks

Use [Astro’s static output](https://docs.astro.build/en/guides/deploy/) and build [VitePress](https://vitepress.dev/guide/what-is-vitepress) under the docs path. Serve a readable description and install instructions without client-side rendering. Keep the primary action and useful links visible on the first screen at common laptop and phone sizes. At high zoom, let the page grow instead of clipping the command or hiding warnings.

- Include a unique title, description, canonical URL, social preview, descriptive links, language and [SoftwareApplication metadata](https://schema.org/SoftwareApplication) reflecting the actual release. Follow [Google Search Essentials](https://developers.google.com/search/docs/essentials).
- Supply a crawlable robots file, an [XML sitemap](https://docs.astro.build/en/guides/integrations-guide/sitemap/) covering both builds, accessible headings and machine-readable Markdown summaries with links to the current guides. Test the served content types and response headers.
- Measure the public URL using [Am I Agent Ready?](https://amiagentready.com/). Its scoring includes business workflows that may not apply to a static utility. Also check [Cloudflare’s separate readiness scan](https://blog.cloudflare.com/agent-readiness/) for discovery and Markdown delivery. Report the date, tool, measured score and actionable gaps. Never invent transactions, services or API endpoints for points.
- Test keyboard navigation, focus, contrast, narrow screens and successful copy on each shell tab. Check that switching platforms changes both the visible and copied command. Test fallback selection when clipboard permission is denied.

## Deploy and recover

Build one static directory with the homepage, installation resources and documentation. Verify it before using [Bunny’s static-site deployment](https://bunny.net/blog/deploy-static-sites-anywhere-with-the-bunny-net-cli/). A deployment makes the site live. Choose an unused subdomain of sandwich.farm after naming. Verify DNS, HTTPS, redirects, direct links to documentation, missing-page responses and the published release manifest. Keep the previous deployment available to restore if a smoke test fails.

Use the public GitHub repository and release URLs in the launch design. Only the owner switches the repository to public. Verify the same downloads with authenticated access before launch. Keep credentials, review materials and unpublished blog drafts out of the web build.
