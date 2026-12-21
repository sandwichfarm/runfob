<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'

const emit = defineEmits(['jump'])
const chapters = ['Get started', 'Live system', 'Troubleshooting']
const guides = [
  {
    name: 'Quick start', chapter: 0, title: 'Your first runner',
    intro: 'Turn a spare PC into a GitHub Actions runner for a private repository.',
    terms: 'requirements hardware macOS Windows Linux USB',
    points: [
      ['A trusted workflow', 'Use reviewed shell or JavaScript jobs. Docker actions and service containers need a different runner.'],
      ['A USB drive you can erase', 'Back up its files first. Prepare the drive on macOS, Windows or Linux.'],
      ['A spare PC', 'Check for an Intel or AMD x86-64 CPU, UEFI USB boot, a keyboard, a display and network access. Confirm Secure Boot compatibility before writing.']
    ]
  },
  {
    name: 'Connect GitHub', chapter: 0,
    intro: 'Start with one private repository. Anyone who can change the workflow can run code on your PC.',
    terms: 'PAT permissions authentication scope runner group register',
    points: [
      ['Choose a target', 'Select your repository in setup. Grant the credential Administration write access to that repository only.'],
      ['Choose a credential', 'For repeated boots, install a dedicated GitHub App. Provide the client ID, installation ID and private key. For a short trial, use an expiring fine-grained token.'],
      ['Check access', 'Run the access check in setup. The first runner registers after you unlock the drive on the spare PC.']
    ],
    note: 'For an organization, grant Self-hosted runners write access and choose a runner group restricted to trusted repositories.',
    preview: ['setup', 'Open setup']
  },
  {
    name: 'Prepare the USB', chapter: 0,
    intro: 'Back up the drive first. Writing the image erases every volume on the selected device.',
    terms: 'toolkits libraries encryption passphrase wifi preload download disk verify eject',
    points: [
      ['Choose your tools', 'Preload toolkits on the USB or download them into RAM at boot. Both options need a connection to GitHub.'],
      ['Protect the profile', 'Choose the keyboard layout, add Wi-Fi if needed and enter the boot passphrase twice. The profile encrypts credentials and settings. The system and tools stay readable.'],
      ['Check the disk', 'Compare the model, capacity and serial number with your USB. Confirm that specific device, wait for the read-back check to pass, then eject.']
    ],
    note: 'If writing stops or verification fails, treat the drive as incomplete. Recheck the device and repeat the write before booting.',
    preview: ['setup', 'Open setup']
  },
  {
    name: 'Run a test job', chapter: 0,
    intro: 'Boot from USB, unlock the profile and wait for an idle worker. Check its labels in GitHub under Settings → Actions → Runners.',
    terms: 'manual workflow YAML runs-on labels dispatch hello world',
    points: [
      ['Add a manual workflow', 'Save the example as .github/workflows/check.yml on the default branch. Replace orchard with your own runner label.'],
      ['Confirm the handoff', 'In Actions, choose Check runner → Run workflow. Match the runner name in the job log to the busy worker. After the job, a new worker takes its place.']
    ],
    sample: `name: Check runner
on: workflow_dispatch
jobs:
  check:
    runs-on: [self-hosted, orchard]
    steps:
      - run: echo "runfob online"`,
    preview: ['live', 'View workers']
  },
  {
    name: 'USB flashing FAQ', chapter: 0, title: 'Why can’t I flash a USB in the browser?',
    intro: 'WebUSB protects mass storage interfaces. A website can’t use WebUSB to write a boot image to an ordinary USB stick.',
    terms: 'web flashing planner local program browser install setup device drive ceiling',
    points: [
      ['Choose Plan USB on the website', 'Pick toolkits, set a worker limit and decide whether to preload the tools. The planner passes only those choices to the runfob command-line tool.'],
      ['Finish on your computer', 'The local Rust CLI checks your GitHub access and asks for a boot passphrase. Only the CLI handles GitHub keys, the passphrase and the list of connected drives.']
    ],
    note: 'Writing erases the entire drive. Check its model, capacity and serial number before you confirm the write in the terminal.',
    preview: ['site', 'Visit the website'], alternate: ['setup', 'Open setup']
  },
  {
    name: 'Boot modes', chapter: 1,
    intro: 'Select the drive in the PC’s UEFI boot menu. At the runfob menu, choose where the system will run.',
    terms: 'safe graphics monitor video blank screen memory remove unplug RAM unlock',
    points: [
      ['USB', 'Use the default for most PCs. Keep the drive plugged in until the PC shuts down. Temporary job files stay in memory.'],
      ['USB · safe graphics', 'Choose this if the dashboard is blank or distorted. The text console provides the same controls. Keep the drive connected.'],
      ['Memory', 'The system checks available RAM, then copies and verifies the files. If memory runs short, choose USB instead.']
    ],
    note: 'In memory mode, wait for explicit permission on screen before unplugging. Once the drive is out, changes only last for this session.',
    preview: ['boot', 'View boot menu'], alternate: ['safe', 'Try safe graphics']
  },
  {
    name: 'Worker limits', chapter: 1,
    intro: 'Each worker accepts one job at a time. The dashboard shows what limits capacity on this PC.',
    terms: 'pause drain resume power shutdown resource capacity slots cpu memory sound gamepad',
    points: [
      ['Check capacity', 'Automatic mode considers available CPU, RAM and temporary workspace. If just one resource runs short, adding a worker could interrupt a job.'],
      ['Change the limit', 'Open Settings and lower the worker ceiling. Busy workers finish their jobs. Watch the active count fall to the new limit.'],
      ['Stop safely', 'Pause new jobs for a short break, or choose Drain and power off. Wait for the PC to shut down before removing the USB.']
    ],
    note: 'Use the arrow keys or a gamepad to inspect a worker’s job and resource use. Enable sound in Settings if you want audible alerts.',
    preview: ['live', 'View workers']
  },
  {
    name: 'Run history', chapter: 1,
    intro: 'Press R on the dashboard to open Runs. By default, runfob keeps history in RAM for this boot only.',
    terms: 'runs past jobs performance metrics timing duration comparison traffic retention logs failures',
    points: [
      ['Find a job', 'Filter by outcome and worker. Open a run to see its elapsed time and how long each step took, when available.'],
      ['Compare runs', 'Check CPU and memory use, then look at network traffic. Compare the job with an earlier run to see what changed.'],
      ['Keep summaries across boots', 'With the USB attached, enable encrypted summaries in Settings and save the change. Run history excludes raw job logs.']
    ],
    note: 'GitHub may require additional Actions read permission for step timings and job results. If a value is unknown, the dashboard shows “Unavailable”.',
    preview: ['runs', 'Open run history']
  },
  {
    name: 'Job stuck in queue', chapter: 2,
    intro: 'Start with the workers on the PC, then compare what GitHub sees with what the workflow requests.',
    terms: 'pending queued idle offline unavailable network DHCP DNS Wi-Fi clock TLS',
    points: [
      ['No worker online', 'Check the network and clock on the dashboard. Try wired Ethernet if Wi-Fi is unavailable. Recheck access if GitHub rejects the credential.'],
      ['All workers busy', 'Wait for a job to finish. If registrations are paused, resume them and watch for an idle worker.'],
      ['Idle worker, waiting job', 'Compare every runs-on label with the worker in GitHub. Confirm that its runner group allows this repository.']
    ],
    note: 'After a correction, confirm that GitHub assigns the job to this PC and the dashboard shows the worker as busy.',
    preview: ['live', 'View workers']
  },
  {
    name: 'Lost drive or passphrase', chapter: 2,
    intro: 'Revoke the credential first. A replacement drive needs a new profile and passphrase.',
    terms: 'USB stolen forgot forgotten password recovery key revoke rotate',
    points: [
      ['Revoke access', 'In GitHub, delete the App private key stored on the drive or revoke the fine-grained token. Ask the owner for help if you lack access.'],
      ['Check recent activity', 'Review workflow runs and runner registrations in the affected repositories. Investigate unexpected jobs before resuming work.'],
      ['Create a fresh profile', 'Generate a new credential. Run setup again, choose a new passphrase and verify the replacement drive.']
    ],
    note: 'Boot the replacement drive and check that the new worker appears in the intended repository or runner group.',
    preview: ['setup', 'Open setup']
  }
]
const current = ref(0)
const article = computed(() => guides[current.value])
const menu = ref(false)
const heading = ref(null)
const shell = ref(null)
const menuButton = ref(null)
const search = ref(null)
const searchOpen = ref(false)
const query = ref('')
const selected = ref(0)
const results = computed(() => {
  const phrase = query.value.toLowerCase().trim()
  const words = phrase.split(/\s+/)
  const startsWithQuery = g => g.name.toLowerCase().startsWith(phrase)
  return guides.filter(g => {
    const all = [g.name, g.title, g.terms, g.intro, g.note, g.sample, ...g.points.flat()].join(' ').toLowerCase()
    return words.every(w => all.includes(w))
  }).sort((a, b) => Number(startsWithQuery(b)) - Number(startsWithQuery(a)))
})

async function read(index) {
  current.value = index
  menu.value = false
  hideSearch()
  await nextTick()
  heading.value.focus({ preventScroll: true })
  if (shell.value.getBoundingClientRect().top < 0) shell.value.scrollIntoView({ block: 'start' })
}
function hideSearch() {
  query.value = ''
  searchOpen.value = false
  selected.value = 0
}
function showSearch() {
  menu.value = false
  searchOpen.value = true
  selected.value = 0
  shell.value.querySelector('[role="listbox"]').scrollTop = 0
}
async function toggleContents() {
  menu.value = !menu.value
  if (!menu.value) return
  await nextTick()
  shell.value.querySelector('[aria-current="page"]').focus({ preventScroll: true })
}
async function moveResult(by) {
  if (!searchOpen.value) showSearch()
  const n = results.value.length
  if (!n) return
  selected.value = (selected.value + by + n) % n
  await nextTick()
  shell.value.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
}
function chooseResult() {
  const target = results.value[selected.value]
  if (target) read(guides.indexOf(target))
}
function hotkey(e) {
  if (e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented) return
  if (e.key === 'Escape' && menu.value) {
    menu.value = false
    menuButton.value.focus()
  }
  if (e.key !== '/' || e.target.closest('input, textarea, [contenteditable]')) return
  e.preventDefault()
  search.value.focus()
}
onMounted(() => window.addEventListener('keydown', hotkey))
onUnmounted(() => window.removeEventListener('keydown', hotkey))
</script>

<template>
  <div ref="shell" class="manual">
    <div class="book-head">
      <div class="masthead">
        <button class="wordmark" aria-label="runfob home" @click="emit('jump', 'site')">
          <img alt="" src="/brand/runfob.svg" width="34" height="34">runfob
        </button>
        <span>Docs</span>
      </div>
      <button ref="menuButton" class="contents-toggle" aria-controls="rf-contents" :aria-expanded="menu" @click="toggleContents">
        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M2 5h16M2 10h16M2 15h16"/></svg>
        {{ menu ? 'Close' : 'Guides' }}
      </button>
      <div class="finder" role="search">
        <svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="8.5" cy="8.5" r="6"/><path d="m13 13 4.5 4.5"/></svg>
        <input ref="search" v-model="query" type="text" role="combobox" placeholder="Search docs" aria-label="Search docs"
          autocomplete="off" spellcheck="false" aria-autocomplete="list" aria-controls="rf-results" :aria-expanded="searchOpen"
          :aria-activedescendant="searchOpen && results.length ? 'rf-result-' + selected : undefined"
          @focus="showSearch" @click="showSearch" @input="showSearch" @blur="hideSearch"
          @keydown.down.prevent="moveResult(1)" @keydown.up.prevent="moveResult(-1)"
          @keydown.enter.prevent="chooseResult" @keydown.esc.prevent.stop="hideSearch(); search.blur()">
        <kbd aria-hidden="true">/</kbd>
        <div v-show="searchOpen" class="matches">
          <div id="rf-results" role="listbox" aria-label="Guides">
            <div v-for="(result, i) of results" :id="'rf-result-' + i" :key="result.name" role="option"
              :aria-selected="selected === i" @mousedown.prevent @click="read(guides.indexOf(result))">
              <span>{{ result.name }}</span><small>{{ chapters[result.chapter] }}</small>
            </div>
          </div>
          <p v-if="!results.length" role="status">No guide found. Try “USB” or “worker”.</p>
        </div>
      </div>
      <button class="setup-link" @click="emit('jump', 'setup')">Setup demo
        <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 16 16 4M5 4h11v11"/></svg>
      </button>
    </div>

    <div class="book-body">
      <nav id="rf-contents" :class="{ expanded: menu }" aria-label="Documentation">
        <div v-for="(chapter, group) in chapters" :key="chapter" class="chapter">
          <p>{{ chapter }}</p>
          <template v-for="(guide, i) in guides" :key="guide.name">
            <button v-if="guide.chapter === group" :aria-current="current === i ? 'page' : undefined" @click="read(i)">
              {{ guide.name }}
            </button>
          </template>
        </div>
      </nav>

      <article aria-labelledby="rf-title">
        <p class="trail">{{ chapters[article.chapter] }} <span aria-hidden="true">/</span> {{ article.name }}</p>
        <h2 id="rf-title" ref="heading" tabindex="-1">{{ article.title || article.name }}</h2>
        <p class="lead">{{ article.intro }}</p>

        <template v-if="current === 0">
          <div class="schematic" aria-label="Setup sequence" role="group">
            <button @click="read(1)">
              <svg viewBox="0 0 152 108" aria-hidden="true">
                <path class="shadow" d="m7 81 94-13 47 17-92 18Z"/>
                <path fill="#ded6c9" d="m15 17 81-9q4-.5 5 4l9 54-84 13-14-57q-1-4 3-5Z"/>
                <path fill="#fffdf7" d="M17 20 99 10l10 55-81 12Z"/>
                <path class="case" d="m22 24 73-9 8 45-72 11Z"/>
                <path stroke="#fff5e7" stroke-width="3.5" d="m38 37 8 5-6 7m13-1 13-2"/>
                <path stroke="#f6bd63" stroke-width="3" d="m41 57 9-1.5m6-1 24-3.5"/>
                <path fill="#d4cabb" d="m26 78 82-13 32 12v5L57 97 26 83Z"/>
                <path fill="#fffdf7" d="m26 78 83-14 31 13-83 15Z"/>
                <path fill="#ded6c9" d="m41 78 65-10 15 5-64 11Z"/>
                <path d="m49 79 60-10m-56 12 61-10m-41 15 15-3 5 2-15 3Z" stroke-width="1.1"/>
              </svg>
              <span>Connect GitHub</span>
            </button>
            <button @click="read(2)">
              <svg viewBox="0 0 152 108" aria-hidden="true">
                <path class="shadow" d="m8 85 81-45 54 12-84 48Z"/>
                <path fill="#b9b2a7" d="m88 31 26-15 26 12v13l-28 17-24-11Z"/>
                <path fill="#fffefa" d="m88 31 27-16 25 13-28 17Z"/>
                <path fill="#292522" d="m105 29 6-4 6 3-6 4Zm11 6 6-4 5 3-6 4Z"/>
                <path fill="#b93312" d="m24 67 62-35 29 13v15L58 94q-6 3-12 0l-20-10q-4-2-4-8v-6Z"/>
                <path fill="#ef4c24" d="M25 64 79 31q6-4 11-2l22 11q6 3 1 7L58 81q-6 4-12 1L25 72q-7-4 0-8Z"/>
                <ellipse cx="42" cy="68" rx="8" ry="4.3" fill="#89290e"/>
                <path fill="#fff8e9" stroke="none" d="m58 51 9-5 25 2-6 15-10 5 6-15Z"/>
                <path stroke="#3b3630" stroke-width="6" d="M38 68C20 66 8 76 10 82s12 9 23 6"/>
                <path stroke="#fff5e7" stroke-width="2.5" d="M38 68C20 66 8 76 10 82s12 9 23 6"/>
              </svg>
              <span>Write USB</span>
            </button>
            <button @click="read(3)">
              <svg viewBox="0 0 152 108" aria-hidden="true">
                <path class="shadow" d="m6 82 66-15 72 14-50 20Z"/>
                <path fill="#bfb8ad" d="M45 73v9l-13 3v3l31 5 13-5v-2l-15-3v-9Z"/>
                <path fill="#eee7da" d="m11 18 6-3 84 9q4 .5 4 5v47l-6 4-88-13Z"/>
                <path fill="#fffefa" d="m11 18 88 9v53L11 68Z"/>
                <path class="case" d="m16 23 78 8v42l-78-10Z"/>
                <path stroke="#fff5e7" stroke-width="2.8" d="m26 36 7 6-7 4m13-1 10 1"/>
                <path stroke="#f6bd63" stroke-width="3" d="m26 54 13 1.5m7 .5 11 1.5"/>
                <path fill="#cdc4b9" d="m91 43 21-9 28 4v44l-20 11-29-4Z"/>
                <path fill="#fffdf7" d="m91 43 21-10 28 4-20 10Z"/>
                <path fill="#f3eddf" d="m91 43 29 4v46l-29-4Z"/>
                <circle fill="#ef4c24" cx="105" cy="57" r="4"/>
                <path d="m97 73 16 2m-16 3 16 2m-16 3 16 2M125 66l10-5m-10 10 10-5m-10 10 10-5m-10 10 10-5"/>
              </svg>
              <span>Boot &amp; run</span>
            </button>
          </div>
          <h3>Before you begin</h3>
        </template>

        <component :is="current === 0 ? 'ul' : 'ol'" class="instructions">
          <li v-for="([label, body], i) in article.points" :key="label">
            <strong>{{ label }}.</strong> {{ body }}
            <pre v-if="article.sample && i === 0"><code>{{ article.sample }}</code></pre>
          </li>
        </component>

        <p v-if="article.note" class="aside">{{ article.note }}</p>
        <div v-if="article.preview" class="actions">
          <button v-for="action in [article.preview, article.alternate].filter(Boolean)" :key="action[0]" @click="emit('jump', action[0])">
            {{ action[1] }} <span aria-hidden="true">↗</span>
          </button>
        </div>
        <div class="pagination">
          <button v-if="current" @click="read(current - 1)">
            <span aria-hidden="true">←</span> {{ guides[current - 1].name }}
          </button>
          <button class="forward" @click="read((current + 1) % guides.length)">
            <span v-if="!current" class="next-label">Next</span>
            {{ guides[(current + 1) % guides.length].name }} <span aria-hidden="true">→</span>
          </button>
        </div>
      </article>
    </div>
  </div>
</template>

<style scoped>
.manual {
  --ink: #211f1e;
  --quiet: #6a615b;
  --paper: #fffefa;
  --porcelain: #fff5e7;
  --rule: #e6dfd5;
  --signal: #ef4c24;
  --rust: #a63a1e;
  --side: 230px;
  --edge: clamp(24px, 5cqi, 70px);
  --grotesk: "Space Grotesk Variable", system-ui, sans-serif;
  --type: "IBM Plex Mono", monospace;
  color: var(--ink);
  background: var(--paper);
  font: 400 16px/1.53 "IBM Plex Sans Variable", system-ui, sans-serif;
  container-type: inline-size;
}
.manual ::selection { background: #f6bd63; color: var(--ink) }
.manual button { border: 0; background: none; padding: 0; display: inline-flex; gap: 8px; align-items: center; text-align: left; line-height: 1.25; border-radius: 4px }
.manual button:hover { color: var(--rust) }
.manual button:focus-visible { outline: 2px solid var(--rust); outline-offset: 2px }
.manual button svg, .finder svg { fill: none; stroke: currentColor; stroke-width: 1.7; stroke-linecap: round; stroke-linejoin: round; width: 18px; height: 18px; flex-shrink: 0 }
.book-head { display: grid; align-items: center; grid-template-columns: var(--side) 1fr auto; min-height: 72px; border-bottom: 1px solid var(--rule); padding-right: 30px }
.masthead { display: flex; align-items: center; padding-left: 26px; gap: 14px }
.masthead span { color: var(--quiet); font-size: 15px; line-height: 1.35; border-left: 1px solid #dcd5cb; padding-left: 14px }
.manual .wordmark { font: 700 26px/1 var(--grotesk); letter-spacing: -.055em; gap: 7px }
.manual .setup-link { min-height: 42px; font-size: 15px; font-weight: 560 }
.setup-link svg { width: 15px; height: 15px }
.manual .contents-toggle { display: none }
.finder { position: relative; display: flex; align-items: center; gap: 10px; height: 39px; padding: 0 10px 0 13px; margin-left: var(--edge); max-width: 343px; border-radius: 7px; color: var(--quiet); border: 1px solid #ddd6cc; background: #faf8f3 }
.finder:focus-within { outline: 2px solid var(--rust); outline-offset: 1px }
.finder input { min-width: 0; flex: 1; height: 100%; padding: 0; border: 0; outline: 0; background: transparent; color: var(--ink); font-size: 15px }
.finder input::placeholder { color: var(--quiet); opacity: 1 }
.finder kbd { border: 1px solid #dcd4cb; border-radius: 4px; background: var(--paper); padding: 1px 6px; font: 500 13px var(--type) }
.matches { position: absolute; top: calc(100% + 9px); left: -1px; min-width: 100%; width: max-content; z-index: 3; background: var(--paper); border: 1px solid var(--rule); border-radius: 8px; padding: 5px; box-shadow: 0 12px 30px #4722091a; font-size: 15px; color: var(--ink) }
.matches [role="listbox"] { overflow: auto; max-height: min(390px, 55dvh) }
.matches [role="option"] { display: flex; align-items: center; gap: 22px; justify-content: space-between; padding: 11px; cursor: pointer; border-radius: 4px }
.matches [role="option"]:hover, .matches [aria-selected="true"] { background: #ffecda; color: var(--rust) }
.matches p { padding: 12px }
.matches small { color: var(--quiet) }
.book-body { display: grid; grid-template-columns: var(--side) minmax(0, 1fr); min-height: 588px }
.manual nav { background: #fbf9f4; border-right: 1px solid var(--rule); padding: 32px 16px }
.chapter + .chapter { margin-top: 29px }
.chapter p { font: 500 11.5px/1.4 var(--type); text-transform: uppercase; letter-spacing: .085em; margin: 0 0 9px 13px; color: var(--quiet) }
.chapter button { position: relative; width: 100%; color: #46413c; font-size: 15px; min-height: 38px; padding: 8px 8px 8px 13px }
.chapter button:hover { background: #f4eee6 }
.chapter button[aria-current] { color: var(--rust); background: #ffeadd; font-weight: 620 }
.chapter button[aria-current]::before { content: ''; position: absolute; left: 0; top: 8px; bottom: 8px; width: 3px; border-radius: 2px; background: var(--signal) }
.manual article { min-width: 0; display: flex; flex-direction: column; justify-self: center; width: 100%; max-width: calc(795px + 2 * var(--edge)); padding: 30px var(--edge) 24px; overflow-wrap: anywhere }
.trail { display: flex; align-items: center; gap: 11px; color: var(--rust); font: 500 12px/1.45 var(--type) }
.trail span { color: #8d8174 }
.manual h2 { font: 700 clamp(34px, 3.8cqi, 45px)/1.1 var(--grotesk); letter-spacing: -.052em; margin: 10px 0 9px; outline: 0 }
.manual h3 { font: 650 23px/1.22 var(--grotesk); letter-spacing: -.035em; margin: 0 0 12px }
.lead { font-size: 18px; line-height: 1.5; color: #514a43; margin: 0 0 22px }
.schematic { display: grid; grid-template-columns: repeat(3, 1fr); border-radius: 8px; border: 1px solid #ecddc7; background: radial-gradient(#87603926 .8px, transparent .9px) center / 12px 12px, var(--porcelain); margin-bottom: 24px; padding: 9px 7px 12px }
.schematic button { flex-direction: column; justify-content: flex-start; position: relative; color: var(--ink); gap: 5px; font: 500 13px/1.35 var(--type) }
.schematic button:hover span { text-decoration: underline; text-underline-offset: 3px }
.schematic button svg { width: min(13cqi, 144px); height: auto; stroke: var(--ink); stroke-width: 1.9 }
.schematic .case { fill: #302d29 }
.schematic .shadow { fill: #ebcfaa; stroke: none }
.schematic button + button::before, .schematic button + button::after { content: ''; position: absolute; top: 42%; color: var(--signal) }
.schematic button + button::before { left: -14%; width: 28%; border-top: 2px dashed }
.schematic button + button::after { left: 14%; width: 8px; height: 8px; border-right: 2px solid; border-top: 2px solid; transform: translate(-100%, -40%) rotate(45deg) }
.instructions { display: grid; gap: 13px; padding: 0 0 0 23px; margin: 0 0 24px; color: #48413b }
.instructions strong { font-weight: 620; color: var(--ink) }
.instructions li { padding-left: 5px }
.instructions li::marker { font: 500 14px var(--type); color: var(--rust) }
ul.instructions { gap: 8px; padding-left: 17px; list-style: square }
ul.instructions li::marker { color: var(--signal) }
.instructions pre { background: #282522; color: #fff5e7; padding: 14px 18px; border-radius: 6px; margin: 13px 0 2px; max-width: 100%; white-space: pre-wrap; overflow-wrap: anywhere; font: 400 13px/1.45 var(--type) }
.aside { color: #504334; border-left: 3px solid #f6bd63; background: var(--porcelain); padding: 12px 16px; font-size: 15px; margin: 0 0 20px }
.actions, .pagination { display: flex; gap: 12px 24px; flex-wrap: wrap }
.actions { margin: 0 0 18px }
.actions button, .pagination button { color: var(--rust); font-weight: 550; font-size: 15px; min-height: 34px }
.actions button:hover, .pagination button:hover { text-decoration: underline; text-underline-offset: 3px }
.pagination { border-top: 1px solid var(--rule); padding-top: 14px; margin-top: auto; justify-content: space-between }
.pagination .forward { margin-left: auto }
.pagination span { font-size: 20px; font-weight: 400 }
.pagination .next-label { color: var(--quiet); font-size: 14px; margin-right: 4px }
@container (max-width: 895px) {
  .book-head, .book-body { --side: 204px; --edge: 28px }
  .masthead { padding-left: 16px; gap: 10px }
  .masthead span { padding-left: 10px }
  .finder { margin-right: 22px }
  .manual nav { padding-inline: 10px }
  .schematic button svg { width: 14.5cqi }
}
@container (max-width: 764px) {
  .book-head { grid-template-columns: 1fr auto; gap: 12px; padding: 14px 20px 16px }
  .masthead { padding: 0 }
  .manual .contents-toggle { display: inline-flex; gap: 6px; font-size: 15px; min-height: 40px }
  .manual .setup-link { display: none }
  .finder { grid-column: 1 / -1; margin: 0; max-width: none; height: 42px }
  .finder input { font-size: 16px }
  .matches { width: 100% }
  .book-body { display: block; min-height: 0 }
  .manual nav { border-right: 0; border-bottom: 1px solid var(--rule); padding: 18px 20px; display: none }
  .manual nav.expanded { display: block }
  .chapter + .chapter { margin-top: 19px }
  .chapter button { min-height: 42px }
  .manual article { padding: 24px 20px }
  .schematic button svg { width: 18cqi }
  .actions button, .pagination button { min-height: 42px }
  .pagination { gap: 4px 12px }
}
@container (max-width: 495px) {
  .matches small, .finder kbd { display: none }
  .schematic { margin-bottom: 20px; padding-inline: 3px; grid-template-columns: repeat(3, minmax(0, 1fr)) }
  .schematic button { font: 550 13px/1.25 "IBM Plex Sans Variable", system-ui, sans-serif; text-align: center; text-wrap: balance }
  .schematic button + button::before { width: 18%; left: -9%; border-top-style: solid }
  .schematic button + button::after { width: 5px; height: 5px; left: 9% }
  .schematic button + button::before, .schematic button + button::after { top: 29% }
  .lead { font-size: 17px }
  .manual h2 { font-size: 32px }
  .manual h3 { font-size: 21px }
  .trail { font-size: 11px; gap: 8px }
  .instructions pre { margin-left: -20px; padding: 12px; font-size: 12px }
}
@container (max-width: 325px) {
  .masthead { gap: 6px }
  .masthead span { padding-left: 6px }
  .manual .wordmark { font-size: 23px; gap: 4px }
  .wordmark img { width: 28px; height: 28px }
}
</style>
