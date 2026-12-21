---
title: A live USB for GitHub Actions
---
<script setup>
import DriveFigure from './.vitepress/theme/DriveFigure.vue'
import { chapters } from './.vitepress/theme/chapters.js'
</script>

<section class="hero">
  <div class="summary">
    <div class="eyebrow">Technical proposal &nbsp; / &nbsp; Live USB</div>
    <h1>GitHub runners<br>from a USB drive.</h1>
    <p>Prepare the drive once. Boot a spare PC, enter one passphrase and let it pick up GitHub Actions jobs. The PC’s internal drives stay unmounted.</p>
    <div class="links"><a class="primary" href="/specification.html">Read the proposal <span>→</span></a><a href="/capacity.html">Try the capacity model <span>↗</span></a></div>
  </div>
  <DriveFigure />
</section>

<section class="decisions" aria-labelledby="review">
  <div><div class="eyebrow">Approved · 21 December 2026</div><h2 id="review">First release scope</h2><p>Boot tests and hardware trials come during implementation. <a href="/technical-review.pdf" download>Download the approved proposal (PDF)</a></p></div>
  <div class="keypoints">
    <a href="/host.html"><strong>Boot a PC</strong><span>Debian 13 on x86-64 UEFI. Choose USB, safe graphics or RAM. macOS, Windows and Linux can prepare the drive.</span><b>→</b></a>
    <a href="/media.html"><strong>Unlock once</strong><span>Encrypt credentials and settings. The boot files stay readable. Preload tools or download them at boot. Both paths need GitHub connectivity.</span><b>→</b></a>
    <a href="/isolation.html"><strong>Run trusted jobs</strong><span>Give each job its own Linux environment. Start with private repositories and restricted groups. Exclude untrusted forks and Docker-based actions.</span><b>→</b></a>
    <a href="/interface.html"><strong>Stay in control</strong><span>Use the Rust wizard once. Change capacity, inspect workers and toggle sound from a keyboard or gamepad on the running PC.</span><b>→</b></a>
  </div>
</section>
<section class="directory">
  <div class="eyebrow">Review in detail</div>
  <h2>Research and delivery plan</h2>
  <div class="index-list">
    <a v-for="c in chapters.slice(1)" :key="c.slug" :href="c.href"><span>{{ c.number }}</span><div><strong>{{ c.name }}</strong><small>{{ c.summary }}</small></div><b>→</b></a>
  </div>
</section>
<section class="closing">
  <div><strong>Design approved</strong><p>The second design round adds job history, step comparisons and a browser-based USB planner.</p></div>
  <a href="/mockups.html">Explore the mockups →</a>
</section>
