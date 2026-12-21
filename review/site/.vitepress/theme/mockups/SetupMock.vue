<script setup>
import { computed, nextTick, onBeforeUnmount, ref, shallowRef } from 'vue'

const emit = defineEmits(['jump'])
const props = defineProps({plan: {type:Object, default:null}})
const terminal = ref()
const filter = ref()
const titles = [
  'Check this computer', 'Connect to GitHub', 'Choose toolkits',
  'Where should the tools live?', 'Set boot defaults', 'Protect your profile',
  'Select a destination', 'Review the drive'
]
const tools = [
  { name: 'Node.js', version: '24 LTS', contents: 'npm, pnpm, Yarn', label: 'node24', mib: 212 },
  { name: 'Python', version: '3.13', contents: 'pip, venv, uv', label: 'python313', mib: 144 },
  { name: 'Rust', version: '1.99', contents: 'cargo, rustfmt, clippy', label: 'rust199', mib: 452 },
  { name: 'Native builds', version: 'GCC 14', contents: 'Make, CMake, pkg-config', label: 'native', mib: 328 }
]
const destinations = [
  { name: 'Kingston DataTraveler', capacity: '32 GB', detail: 'USB 3.2 · FIELD', serial: '8C42' },
  { name: 'SanDisk Ultra', capacity: '64 GB', detail: 'USB 3.0 · MEDIA', serial: 'B907' },
  { name: 'Disk image', capacity: '4 GiB', detail: 'Create a new runfob.img file', serial: '' }
]
const preferences = [
  ['Network', 'Wired DHCP', 'Saved Wi-Fi · studio'],
  ['Keyboard', 'English (US)', 'Hungarian', 'German'],
  ['Extra label', 'None', 'lab', 'build'],
  ['Worker limit', 'Automatic', '1 worker', '2 workers', '4 workers'],
  ['Sound', 'Muted', 'On']
]
const defaults = ref([1, 1, 1, Math.max(0,[0,1,2,4].indexOf(props.plan?.cap))+1, 1])
const phase = ref('setup')
const step = ref(2)
const query = ref('')
const selected = ref(new Set(props.plan
  ? tools.filter(t=>props.plan.tools.includes(t.label)).map(t=>t.label)
  : ['node24', 'python313', 'rust199']))
const target = ref('repo')
const credential = ref('app')
const delivery = ref(props.plan?.delivery==='fetch'?'fetch':'preload')
const unlock = ref(false)
const destination = shallowRef(null)
const confirmed = ref(false)
const historyOpen = ref(false)
const progress = ref(0)
let timer
const size = n => n < 1024 ? n + ' MiB' : (n / 1024).toFixed(2) + ' GiB'
const chosen = computed(() => tools.filter(t => selected.value.has(t.label)))
const matches = computed(() => tools.filter(t =>
  [t.name, t.version, t.contents, t.label].join(' ').toLowerCase().includes(query.value.trim().toLowerCase())
))
const toolMiB = computed(() => chosen.value.reduce((sum, t) => sum + t.mib, 0))
const packSize = computed(() => toolMiB.value + 256)
const diskSize = computed(() => 704 + (delivery.value === 'preload' ? packSize.value : 0))
const targetName = computed(() => target.value === 'repo' ? 'orchard/api' : 'orchard · trusted builds')
const access = computed(() => credential.value === 'app' ? 'GitHub App' : 'Fine-grained token')
const phrase = computed(() => 'ERASE ' + destination.value?.serial)
const trail = computed(() => [
  ['Host checks', 'macOS · arm64 · 2 USB drives'],
  ['GitHub', targetName.value + ' · ' + access.value],
  ['Toolkits', chosen.value.map(t => t.name).join(', ') || 'Base only'],
  ['Delivery', delivery.value === 'preload' ? 'Preload on USB' : 'Download at boot'],
  ['Defaults', preferences.map((p, i) => p[defaults.value[i]]).join(' · ')],
  ['Profile', 'Encrypted · passphrases match'],
  ['Destination', destination.value ? [destination.value.name, destination.value.capacity, destination.value.serial].filter(Boolean).join(' · ') : 'None']
])
const recent = computed(() => trail.value.slice(historyOpen.value ? 0 : Math.max(0, step.value-2), step.value))
const guarded = computed(() => step.value === 7 && Boolean(destination.value?.serial))
const blocked = computed(() => (step.value === 5 && !unlock.value) || (step.value === 6 && !destination.value) || (guarded.value && !confirmed.value))
const action = computed(() => ({
  cancelled: 'Start over', failed: 'Select again', interrupted: 'Select again', finished: 'See boot menu',
  writing: 'Finish simulation', setup: step.value === 7 ? 'Simulate write' : 'Continue'
})[phase.value])
const writeSteps = computed(() => [
  delivery.value === 'preload' ? 'Download the OS and toolkits' : 'Download the OS and toolkit manifest',
  'Check signatures and encrypted profile',
  destination.value?.serial ? 'Recheck drive identity and lock volumes' : 'Reserve a new image file',
  delivery.value === 'preload' ? 'Write boot files, tools and profile' : 'Write boot files and profile',
  'Read back every written block',
  destination.value?.serial ? 'Eject USB drive' : 'Close disk image'
])

function toggle(tool) {
  const values = selected.value
  if (values.has(tool.label)) values.delete(tool.label)
  else values.add(tool.label)
}
function focusStage() {
  nextTick(() => {
    const prompt = terminal.value?.querySelector('[data-prompt]')
    if (!prompt) return
    prompt.focus({preventScroll: true})
    const bounds = prompt.getBoundingClientRect()
    if (bounds.top < 0 || bounds.bottom > window.innerHeight) prompt.scrollIntoView({block: 'start'})
  })
}
function focusButton(event) {
  // WebKit leaves clicked buttons unfocused. Keep arrow keys and Esc in the CLI.
  event.target.closest('button')?.focus({preventScroll: true})
}
function go(next) {
  phase.value = 'setup'
  historyOpen.value = false
  query.value = ''
  confirmed.value = false
  if (next <= 6) destination.value = null
  if (next < 5) unlock.value = false
  step.value = next
  focusStage()
}
function cancel() {
  clearInterval(timer)
  if (phase.value === 'writing') {
    fail(true)
    return
  }
  phase.value = 'cancelled'
  focusStage()
}
function back() {
  if (phase.value === 'setup' && step.value > 0) go(step.value - 1)
  else if (phase.value === 'writing' || phase.value === 'setup') cancel()
}
function fail(interrupted = false) {
  clearInterval(timer)
  phase.value = interrupted ? 'interrupted' : 'failed'
  destination.value = null
  confirmed.value = false
  focusStage()
}
function finish() {
  clearInterval(timer)
  phase.value = 'finished'
  progress.value = 100
  focusStage()
}
function advance() {
  if (phase.value === 'cancelled') {
    defaults.value = [1,1,1,1,1]
    selected.value = new Set()
    target.value = 'repo'
    credential.value = 'app'
    delivery.value = 'preload'
    go(0)
  } else if (phase.value === 'failed' || phase.value === 'interrupted') go(6)
  else if (phase.value === 'finished') emit('jump', 'boot')
  else if (phase.value === 'writing') finish()
  else if (!blocked.value) {
    if (step.value < 7) go(step.value+1)
    else {
      progress.value = 0
      phase.value = 'writing'
      focusStage()
      timer = setInterval(() => {
        progress.value += 5
        if (progress.value >= 100) finish()
      }, 240)
    }
  }
}
function keyboard(e) {
  if (e.altKey || e.ctrlKey || e.metaKey || e.isComposing) return
  const typing = e.target === filter.value
  if (e.key === 'Escape') {
    e.preventDefault()
    if (typing && query.value) query.value = ''
    else if (typing) focusStage()
    else back()
  } else if (e.key === '/' && !typing && filter.value) {
    e.preventDefault()
    filter.value.focus()
  } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
    const options = [...terminal.value.querySelectorAll('[data-choice]')]
    if (!options.length) return
    e.preventDefault()
    const pos = options.indexOf(e.target)
    const forward = e.key === 'ArrowDown'
    options[pos < 0 ? (forward ? 0 : options.length-1) : (pos + (forward ? 1 : -1) + options.length) % options.length].focus()
  } else if (e.key === 'Enter' && !e.repeat && (typing || e.target.hasAttribute('data-prompt') || (step.value===2 && e.target.hasAttribute('data-choice')))) {
    e.preventDefault()
    advance()
  }
}
onBeforeUnmount(() => clearInterval(timer))
</script>

<template>
  <section ref="terminal" class="terminal" aria-label="runfob setup simulation" @click.capture="focusButton" @keydown="keyboard">
    <div class="topline">
      <span class="cmd"><img src="/brand/runfob.svg" alt="" width="30" height="30"> <b>runfob</b> setup</span>
      <span class="demo">Demo <span>· Sample data only</span></span>
    </div>

    <div class="sheet">
      <div class="meter">
        <span>{{ phase === 'setup' ? 'Prepare a USB drive' : 'USB simulation' }}</span>
        <span class="ticks" aria-hidden="true"><i v-for="i in titles.length" :key="i" :class="{reached: i <= step+1}"></i></span>
        <span>{{ String(step+1).padStart(2,'0') }} / 08</span>
      </div>
      <div v-if="phase === 'setup'" class="flow">
        <button v-if="step>2 && step!==7" class="earlier" :aria-expanded="historyOpen" @click="historyOpen=!historyOpen">
          {{ historyOpen ? '− Hide' : '+ Show' }} {{ step-2 }} earlier {{ step===3 ? 'step' : 'steps' }}
        </button>
        <template v-if="step!==7">
          <button v-for="row in recent" :key="row[0]" class="done" @click="go(trail.indexOf(row))">
            <span class="mark" aria-hidden="true">✓</span><strong>{{ row[0] }}</strong><span>{{ row[1] }}</span><span class="edit">Edit</span>
          </button>
        </template>

        <div class="question">
          <div class="prompt" data-prompt data-initial-focus tabindex="0" role="heading" aria-level="3">
            <span class="mark" aria-hidden="true">◆</span>{{ titles[step] }}
          </div>
          <div class="answers">
            <template v-if="step===0">
              <p>Prepare on this Mac. Boot on an x86-64 UEFI PC.</p>
              <dl class="facts">
                <dt>Setup host</dt><dd>macOS · Apple silicon</dd>
                <dt>Download space</dt><dd>24 GiB free</dd>
                <dt>Network</dt><dd>GitHub reachable</dd>
                <dt>USB drives</dt><dd>2 eligible · none selected</dd>
              </dl>
              <p>Check USB boot and Secure Boot support on the target PC.</p>
              <p class="gold">Use trusted private workflows. Docker and service containers are unavailable.</p>
            </template>
            <template v-else-if="step===1">
              <p>Allow jobs from a private repository or a restricted group.</p>
              <button v-for="row in [['repo','Private repository','orchard/api'],['org','Organization group','orchard · trusted builds']]" :key="row[0]" class="choice" data-choice :aria-pressed="target===row[0]" @click="target=row[0]">
                <span class="pick" aria-hidden="true">{{ target===row[0] ? '●' : '○' }}</span><b>{{row[1]}}</b><span>{{row[2]}}</span>
              </button>
              <p class="gold">Requires {{ target==='repo' ? 'Administration · write on orchard/api' : 'Self-hosted runners · write on orchard' }}</p>
              <button v-for="row in [['app','GitHub App','Private key · ••••••••'],['pat','Fine-grained token','Expires in 30 days · ••••••••']]" :key="row[0]" class="choice" data-choice :aria-pressed="credential===row[0]" @click="credential=row[0]">
                <span class="pick" aria-hidden="true">{{ credential===row[0] ? '●' : '○' }}</span><b>{{row[1]}}</b><span>{{row[2]}}</span>
              </button>
              <p>Sample read check passed. Registration happens after unlock.</p>
            </template>
            <template v-else-if="step===2">
              <p v-if="plan" class="gold">USB plan loaded. Review the tools and defaults.</p>
              <p>Git, shell tools, certificates and the Actions runner are included.</p>
              <label class="search">
                <span aria-hidden="true">/</span>
                <input ref="filter" v-model="query" type="search" autocomplete="off" spellcheck="false" maxlength="48" aria-label="Search toolkits" aria-keyshortcuts="/" placeholder="Search toolkits or libraries">
                <span>{{matches.length}} of {{tools.length}}</span>
              </label>
              <div class="choices" role="group" aria-label="Toolkits">
                <button v-for="tool of matches" :key="tool.label" class="choice toolkit" data-choice :aria-pressed="selected.has(tool.label)" @click="toggle(tool)">
                  <span class="pick" aria-hidden="true">{{ selected.has(tool.label) ? '[✓]' : '[ ]' }}</span>
                  <b>{{ tool.name }}</b><span class="version">{{ tool.version }}</span><span class="libraries">{{ tool.contents }}</span><span class="tag">{{tool.label}}</span><span class="bytes">{{ size(tool.mib) }}</span>
                </button>
                <p v-if="!matches.length" class="empty" role="status">No matches. <button class="link" @click="query='';filter.focus()">Clear filter</button></p>
              </div>
              <div class="summary" role="status"><span>{{selected.size}} selected · {{ size(toolMiB) }} extra</span><span class="shortcuts">↑ ↓ move &nbsp; Space toggle &nbsp; / search</span></div>
            </template>
            <template v-else-if="step===3">
              <p>The OS always boots from the drive. Choose how to load the runner and tools.</p>
              <button v-for="row in [['preload','Preload on USB',size(704+packSize)+' on drive · no tool download'],['fetch','Download at boot','704 MiB on drive · '+size(packSize)+' per boot']]" :key="row[0]" data-choice class="choice" :aria-pressed="delivery===row[0]" @click="delivery=row[0]">
                <span class="pick" aria-hidden="true">{{delivery===row[0] ? '●' : '○'}}</span><b>{{row[1]}}</b><span>{{row[2]}}</span>
              </button>
              <p v-if="delivery==='fetch'" class="gold">Private downloads use a separate read-only token · ••••••••</p>
              <p>{{ delivery==='fetch' ? size(packSize)+' of RAM is needed for the downloaded files.' : 'Preloading avoids a download at every boot.' }} Jobs still need GitHub connectivity.</p>
              <p>Choose USB or RAM mode on the boot screen.</p>
            </template>
            <template v-else-if="step===4">
              <p>Choose a row to cycle its value.</p>
              <button v-for="(row,i) in preferences" :key="row[0]" data-choice class="choice pref" @click="defaults[i]=defaults[i]%(row.length-1)+1">
                <b>{{row[0]}}</b><span>{{row[defaults[i]]}}</span><span aria-hidden="true">↻</span>
              </button>
              <p>Capacity follows the available CPU, RAM and workspace.</p>
            </template>
            <template v-else-if="step===5">
              <p>Use one passphrase at boot to unlock settings and credentials.</p>
              <dl class="facts">
                <dt>Keyboard</dt><dd>{{ preferences[1][defaults[1]] }}</dd>
                <dt>Passphrase</dt><dd>{{unlock ? '••••••••••••••••' : '—'}}</dd>
                <dt>Confirm</dt><dd>{{unlock ? '••••••••••••••••  ✓ Match' : '—'}}</dd>
              </dl>
              <button data-choice class="link" :aria-pressed="unlock" @click="unlock=!unlock">{{ unlock ? 'Clear sample passphrase' : 'Use sample passphrase' }}</button>
              <p class="gold">Boot files stay readable. If you lose the passphrase, revoke your credentials and prepare a new profile.</p>
            </template>
            <template v-else-if="step===6">
              <p>Choose a USB drive or save a disk image. Internal and system disks are excluded.</p>
              <button v-for="drive in destinations" :key="drive.name" class="choice disk" data-choice :aria-pressed="destination===drive" @click="destination=drive">
                <span class="pick" aria-hidden="true">{{destination===drive ? '●' : '○'}}</span>
                <b>{{drive.name}}</b><span>{{drive.detail}}</span><span>{{drive.serial ? '…'+drive.serial : 'File'}}</span><span class="bytes">{{drive.capacity}}</span>
              </button>
              <p class="gold">{{ destination?.serial ? 'A real write would erase all volumes on this drive.' : 'Nothing is written in this demo.' }}</p>
            </template>
            <template v-else>
              <button v-for="i in [1,2,3,4,5,6]" :key="i" class="done review" @click="go(i)">
                <strong>{{trail[i][0]}}</strong><span>{{trail[i][1]}}</span><span class="edit">Edit</span>
              </button>
              <p v-if="guarded" class="gold">A real write would erase all data on {{destination.name}} …{{destination.serial}}. This demo never accesses disks.</p>
              <p v-else>Preview creating an image with {{ size(diskSize) }} of verified data. No USB device will be opened.</p>
              <button v-if="guarded" data-choice class="link" :aria-pressed="confirmed" @click="confirmed=!confirmed">
                {{confirmed ? '✓ Demo phrase matches' : 'Fill demo confirmation'}} · {{phrase}}
              </button>
            </template>
          </div>
        </div>
      </div>
      <div v-else class="flow end">
        <div class="prompt" data-prompt data-initial-focus tabindex="0" role="heading" aria-level="3">
          <span class="mark" aria-hidden="true">{{phase==='finished' ? '✓' : '◆'}}</span>
          {{ {cancelled:'Setup cancelled',writing:'Simulating the write',failed:'Verification failed',interrupted:'Simulation interrupted',finished:'Simulation complete'}[phase] }}
        </div>
        <div class="answers">
          <template v-if="phase==='writing'">
            <p>{{destination.name}} · {{size(diskSize)}} · {{progress}}%</p>
            <progress :value="progress" max="100" aria-label="Simulated write progress"></progress>
            <div v-for="(line,i) in writeSteps" :key="line" class="operation" :class="{gold:i===Math.floor(progress * writeSteps.length / 100)}">
              {{progress * writeSteps.length >= (i+1)*100 ? '✓' : progress * writeSteps.length >= i*100 ? '›' : '·'}} {{line}}
            </div>
            <button class="link" @click="fail()">Simulate a read-back failure</button>
          </template>
          <template v-else-if="phase==='finished'">
            <p>{{destination.name}} · {{size(diskSize)}} · read-back verified</p>
            <p class="gold">{{ destination.serial ? 'Drive ejected. Ready to boot.' : 'Image saved. Write it to a USB drive before booting.' }}</p>
            <p>Choose the drive in your PC’s UEFI menu. Unlock it once to start workers for {{targetName}}.</p>
            <p>This was a simulation. No files or disks changed.</p>
            <button class="link" @click="go(0)">Restart walkthrough</button>
          </template>
          <template v-else-if="phase==='failed' || phase==='interrupted'">
            <p class="gold">The simulated output is incomplete. Do not boot from an unverified drive.</p>
            <p>Check the connection and select the target again. The earlier confirmation has been cleared.</p>
          </template>
          <p v-else>No device was opened. Your sample selections will reset.</p>
        </div>
      </div>
    </div>
    <div class="bottom">
      <button v-if="phase==='setup' && step>0" class="back" @click="back"><kbd>Esc</kbd> Back</button>
      <button v-if="phase==='setup'" class="back" @click="cancel">Cancel</button>
      <button v-if="phase==='writing'" class="back" @click="cancel"><kbd>Esc</kbd> Stop</button>
      <button class="next" :disabled="phase==='setup' && blocked" @click="advance">{{action}} <span aria-hidden="true">↵</span></button>
    </div>
  </section>
</template>

<style scoped>
.terminal {
  --ink: #fff5e7;
  --dim: #bbb2a7;
  --ember: #ff855f;
  --gold: #f6bd63;
  --paper: #1b1a19;
  --rule: #403c38;
  --mark: 20px;
  --indent: 34px;
  --pad: clamp(20px, 3.8vw, 48px);
  display: flex;
  flex-direction: column;
  min-height: 620px;
  width: 100%;
  min-width: 0;
  container-type: inline-size;
  background: var(--paper);
  color: var(--ink);
  color-scheme: dark;
  -webkit-tap-highlight-color: rgb(255 133 95 / 18%);
  font: 400 14px/1.5 'IBM Plex Mono', ui-monospace, monospace;
  text-rendering: optimizeLegibility;
  font-variant-numeric: tabular-nums;
}
.terminal button {
  padding: 0;
  border: none;
  background: transparent;
  text-align: left;
  font: inherit;
  color: inherit;
}
.terminal :focus-visible { outline: 2px solid var(--ember); outline-offset: 3px }
.terminal ::selection { background: var(--gold); color: var(--paper) }
.terminal b, .terminal strong { font-weight: 600 }
.topline, .bottom, .cmd, .meter, .summary, .search {
  display: flex;
  align-items: center;
  gap: 12px;
}
.topline, .bottom {
  padding: 0 var(--pad);
  min-height: 66px;
  background: #211f1d;
}
.topline { border-bottom: 1px solid var(--rule) }
.cmd { color: var(--dim); gap: 10px; font-size: 15px }
.cmd b {
  color: var(--ink);
  font: 700 25px/1 'Space Grotesk Variable', sans-serif;
  letter-spacing: -.06em;
}
.demo { margin-left: auto; font-size: 12px; color: var(--gold) }
.demo::before { content: '◇'; margin-right: .55em }
.demo span { color: var(--dim) }
.sheet { flex: 1; padding: 22px var(--pad) 25px }
.meter {
  padding-left: 3px;
  font-size: 12px;
  letter-spacing: .06em;
  color: var(--dim);
  text-transform: uppercase;
}
.meter span:last-child { color: var(--ink); letter-spacing: 0 }
.ticks { display: flex; margin-left: auto; gap: 4px }
.ticks i { width: clamp(8px,2.1cqw,26px); height: 5px; background: #514a43 }
.ticks .reached { background: #ef4c24 }
.flow { position: relative; margin-top: 15px }
.flow::before {
  content: '';
  position: absolute;
  top: 15px;
  bottom: 8px;
  left: calc(var(--mark)/2);
  width: 1px;
  background: #5b5148;
}
.flow::after {
  content: '';
  position: absolute;
  bottom: 8px;
  left: calc(var(--mark)/2);
  width: 10px;
  border-bottom: 1px solid #5b5148;
}
.terminal .earlier {
  margin-left: var(--indent);
  font-size: 12px;
  min-height: 28px;
  color: var(--dim);
}
.terminal .done, .prompt {
  display: grid;
  align-items: center;
  position: relative;
  column-gap: calc(var(--indent) - var(--mark));
  width: 100%;
}
.terminal .done {
  grid-template-columns: var(--mark) 15ch minmax(0,1fr) max-content;
  min-height: 33px;
  padding: 4px 0;
  color: var(--dim);
  font-size: 13px;
}
.done strong { color: var(--ink); font-weight: 500 }
.done .edit {
  color: var(--dim);
  text-decoration: underline;
  text-decoration-color: #796e62;
  text-underline-offset: .27em;
  font-size: 12px;
}
.terminal .done:hover .edit, .terminal .earlier:hover, .terminal .back:hover { color: var(--ember) }
.terminal .done.review {
  grid-template-columns: 15ch minmax(0,1fr) max-content;
  min-height: 39px;
  border-bottom: 1px solid var(--rule);
}
.mark { display: block; width: var(--mark); text-align: center; background: var(--paper); color: var(--gold) }
.prompt {
  grid-template-columns: var(--mark) 1fr;
  width: fit-content;
  max-width: 100%;
  margin-top: 14px;
  color: var(--ink);
  font-size: 18px;
  font-weight: 600;
  letter-spacing: -.02em;
}
.prompt .mark { color: var(--ember); font-size: 16px }
.answers { padding-left: var(--indent); color: var(--dim) }
.answers p { margin: 15px 0; max-width: 82ch }
.answers p:first-child { margin-top: 5px }
.answers p:last-child { margin-bottom: 0 }
.answers .gold { color: var(--gold) }
.facts {
  display: grid;
  grid-template-columns: 18ch 1fr;
  margin: 22px 0;
  row-gap: 13px;
}
.facts dd { margin: 0; color: var(--ink) }
.search {
  gap: 10px;
  min-height: 41px;
  padding-inline: 12px;
  color: var(--dim);
  background: #292623;
  border-bottom: 1px solid #796b60;
  font-size: 13px;
}
.search > span:first-child { font-size: 17px; color: var(--ember); font-weight: 600 }
.search input {
  flex: 1;
  min-width: 0;
  padding: 0;
  color: var(--ink);
  background: transparent;
  border: none;
  outline: none;
  caret-color: var(--ember);
}
.search input::placeholder { opacity: 1; color: var(--dim) }
.search:focus-within { outline: 2px solid var(--ember); outline-offset: 1px }
.choices { margin-block: 6px; min-height: 168px }
.terminal .choice {
  display: grid;
  grid-template-columns: 3ch 22ch minmax(0,1fr);
  width: 100%;
  align-items: center;
  gap: 14px;
  min-height: 44px;
  padding: 8px 12px;
  color: var(--dim);
}
.terminal .choice.toolkit {
  min-height: 42px;
  grid-template-columns: 3ch minmax(14ch,1.1fr) minmax(7ch,.65fr) minmax(22ch,2fr) minmax(10ch,.8fr) 8ch;
}
.terminal .choice.disk { grid-template-columns: 3ch 24ch minmax(0,1fr) 8ch 8ch }
.terminal .choice.pref { grid-template-columns: 23ch 1fr max-content; border-bottom: 1px solid var(--rule) }
.choice .pick { white-space: pre; color: var(--dim) }
.choice b, .choice.pref span { color: var(--ink) }
.choice[aria-pressed=true] .pick, .choice.pref span:last-child { color: var(--ember); font-weight: 600 }
.choice[aria-pressed=true] .tag { color: var(--gold) }
.choice .version, .choice .bytes, .choice .tag, .choice .libraries { font-size: 13px }
.choice .bytes { text-align: right }
.choice[aria-pressed=true]:not(.toolkit) { background: #33251f }
.terminal .choice:is(:focus-visible,:hover) { background: #3a2a23; box-shadow: inset 3px 0 var(--ember) }
.terminal .choice:focus-visible { outline-offset: 0 }
.summary {
  justify-content: space-between;
  flex-wrap: wrap;
  padding-top: 12px;
  border-top: 1px solid var(--rule);
  color: var(--ink);
  font-size: 13px;
}
.shortcuts { color: var(--dim); font-size: 12px }
.terminal .link {
  min-height: 40px;
  padding-block: 7px;
  color: var(--ember);
  text-decoration: underline;
  text-underline-offset: .25em;
}
.terminal .link:hover { color: var(--ink) }
.end .answers { margin-top: 15px }
.operation { padding-block: 4px; white-space: pre-wrap }
progress {
  display: block;
  width: 100%;
  height: 7px;
  padding: 0;
  margin: 0 0 16px;
  background: var(--rule);
  accent-color: var(--ember);
  appearance: none;
  border: none;
}
progress::-webkit-progress-bar { background: var(--rule) }
progress::-webkit-progress-value { background: #ef4c24 }
progress::-moz-progress-bar { background: #ef4c24 }
.bottom { min-height: 74px; gap: 26px; border-top: 1px solid var(--rule) }
.terminal .back { min-height: 44px; font-size: 13px; color: var(--dim) }
.back kbd {
  padding: 2px 6px;
  border: 1px solid #62584f;
  border-radius: 3px;
  font: inherit;
  color: var(--ink);
}
.terminal .next {
  min-height: 42px;
  padding: 8px 18px;
  margin-left: auto;
  border-radius: 4px;
  font-weight: 600;
  color: #1b1512;
  background: var(--ember);
}
.next span { margin-left: .6em }
.terminal .next:hover:enabled { background: #ffa184 }
.terminal .next:disabled { cursor: not-allowed; color: #c8bfb4; background: var(--rule) }

@container (max-width: 810px) {
  .terminal .choice { column-gap: 9px }
  .terminal .choice.toolkit { grid-template-columns: 3ch 1fr 8ch 11ch 8ch; row-gap: 2px }
  .toolkit .libraries { grid-column: 2 / -1; grid-row: 2 }
  .terminal .choice.disk { grid-template-columns: 3ch 1fr 7ch 7ch; row-gap: 2px }
  .disk > span:nth-child(3) { grid-column: 2 / -1; grid-row: 2 }
}
@container (max-width: 620px) {
  .topline, .sheet, .bottom { --pad: 17px; --mark: 15px; --indent: 24px; font-size: 13px }
  .topline, .bottom { min-height: 62px }
  .demo span, .shortcuts { display: none }
  .meter { font-size: 11px; gap: 8px }
  .ticks { gap: 2px }
  .sheet { padding-block: 16px 21px }
  .flow { margin-top: 12px }
  .terminal .done, .terminal .done.review {
    grid-template-columns: var(--mark) minmax(0,1fr) max-content;
    padding-block: 6px;
  }
  .terminal .done.review { grid-template-columns: minmax(0,1fr) max-content }
  .done strong { grid-column: 2 }
  .done.review strong { grid-column: 1 }
  .done span:not(.mark,.edit) { grid-column: 2 / -1; font-size: 12px }
  .done.review span:not(.edit) { grid-column: 1 / -1 }
  .done .edit { grid-row: 1; grid-column: -2 }
  .prompt { font-size: 16px; margin-top: 10px }
  .answers p { margin-block: 12px }
  .search { font-size: 12px; gap: 7px; padding-inline: 8px }
  .search input { font-size: 13px }
  .terminal .choice, .terminal .choice.disk, .terminal .choice.toolkit {
    grid-template-columns: 3ch minmax(0,1fr) max-content;
    padding: 9px 5px;
    column-gap: 8px;
    row-gap: 2px;
  }
  .terminal .choice:not(.pref,.disk,.toolkit) b { grid-column: 2 / -1 }
  .terminal .choice:not(.pref,.disk,.toolkit) span:last-child { grid-column: 2 / -1; font-size: 12px }
  .terminal .choice.pref { grid-template-columns: 12ch minmax(0,1fr) 2ch }
  .toolkit .version { grid-column: 2; grid-row: 2 }
  .toolkit .libraries { grid-column: 2 / -1; grid-row: 3 }
  .toolkit .tag, .disk span:nth-child(4) { grid-column: 3; grid-row: 2; text-align: right }
  .disk > span:nth-child(3) { grid-column: 2; font-size: 12px }
  .toolkit .bytes, .disk .bytes { grid-column: 3; grid-row: 1 }
  .toolkit .libraries, .toolkit .tag, .toolkit .version, .choice .bytes { font-size: 12px }
  .facts { grid-template-columns: 13ch 1fr; gap: 12px }
  .facts dd { overflow-wrap: anywhere }
  .bottom { gap: 15px }
  .terminal .next { padding-inline: 12px }
  .terminal .back kbd { display: none }
}
@container (max-width: 390px) {
  .cmd { font-size: 13px; gap: 7px }
  .cmd b { font-size: 21px }
  .cmd img { width: 26px; height: 26px }
  .meter { padding-left: 0; font-size: 10px; gap: 5px }
  .ticks i { width: 6px }
  .search span:last-child, .next span { display: none }
  .terminal .choice { overflow-wrap: anywhere }
  .terminal .choice.disk b { grid-column: 2 / -1 }
  .disk .bytes { grid-row: 3; grid-column: 2; text-align: left }
  .terminal .choice.pref { grid-template-columns: 1fr auto }
  .choice.pref span:nth-child(2) { grid-row: 2 }
  .facts { grid-template-columns: 1fr; row-gap: 2px }
  .facts dd { margin-bottom: 7px }
  .terminal .back, .terminal .next { font-size: 12px }
  .bottom { gap: 12px }
}
@media (pointer: coarse) {
  .search input { font-size: 16px }
  .search input::placeholder { font-size: 12px }
}
</style>
