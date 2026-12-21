<script setup>
import { computed, nextTick, ref } from 'vue'
import { RUNS, formatTime, summary } from './runHistory.mjs'

const emit = defineEmits(['jump'])
const screen = ref()
const panel = ref('workers')
const returnTo = ref('workers')
const runsOrigin = ref('workers')
const selected = ref(0)
const setting = ref(0)
const sound = ref(false)
const paused = ref(false)
const ceiling = ref(3)
const target = computed(() => paused.value ? 0 : ceiling.value)
const draining = computed(() => Math.max(0, 2 - target.value))
const capacity = computed(() => Math.max(2, target.value))
const jobs = [
  { task: 'Build Linux x64', workflow: 'Release', branch: 'main', elapsed: '05:48', cpu: '168%', memory: '2.3', note: 'Compiling dependencies' },
  { task: 'Integration tests', workflow: 'Checks', branch: 'feat/cache', elapsed: '02:16', cpu: '123%', memory: '1.6', note: 'Running the test suite' },
  { task: 'Waiting for a job', workflow: '-', branch: '-', elapsed: '--:--', cpu: '0%', memory: '0.2', note: 'Listening for a job' }
]
const workers = computed(() => jobs.map((job, i) => {
  const active = i < 2
  const excess = i >= target.value
  const state = active ? (excess ? 'draining' : 'busy') : (excess ? 'offline' : 'idle')
  return {
    ...job,
    name: 'worker-0' + (i + 1),
    state,
    task: state === 'offline' ? '-' : job.task,
    memory: state === 'offline' ? '-' : job.memory + ' GiB',
    cpu: state === 'offline' ? '-' : job.cpu,
    note: state === 'offline' ? 'Waiting for capacity' : job.note
  }
}))
const worker = computed(() => workers.value[selected.value])
const totals = summary(RUNS)
const perPage = 4
const pageCount = Math.ceil(RUNS.length / perPage)
const runIndex = ref(0)
const run = computed(() => RUNS[runIndex.value])
const page = computed(() => Math.floor(runIndex.value / perPage))
const pageStart = computed(() => page.value * perPage)
const visibleRuns = computed(() => RUNS.slice(pageStart.value, pageStart.value + perPage))
const inHistory = computed(() => panel.value === 'runs' || panel.value === 'run')
const rule = '-'.repeat(80)
const settings = computed(() => [
  { name: 'Worker limit', value: ceiling.value + ' / 3' },
  { name: 'New jobs [P]', value: paused.value ? 'paused' : 'enabled' },
  { name: 'Sound [M]', value: sound.value ? 'on' : 'off' }
])
function focusAction() {
  nextTick(() => screen.value?.querySelector('[data-initial-focus]')?.focus({ preventScroll: true }))
}
function open(name) {
  if (name === 'settings') returnTo.value = panel.value
  if (name === 'runs' && ['workers', 'detail'].includes(panel.value)) runsOrigin.value = panel.value
  panel.value = name
  focusAction()
}
function back() {
  if (panel.value === 'settings') open(returnTo.value)
  else if (panel.value === 'run') open('runs')
  else if (panel.value === 'runs') open(runsOrigin.value)
  else open('workers')
}
function selectRun(index) {
  runIndex.value = (index + RUNS.length) % RUNS.length
  focusAction()
}
function changePage(by) {
  const next = (page.value + by + pageCount) % pageCount
  selectRun(next * perPage)
}
function move(by) {
  if (inHistory.value) return selectRun(runIndex.value + by)
  const cursor = panel.value === 'settings' ? setting : selected
  const n = panel.value === 'settings' ? settings.value.length : workers.value.length
  cursor.value = (cursor.value + by + n) % n
  focusAction()
}
function adjust(index, by = 0) {
  setting.value = index
  if (index === 0) ceiling.value = by === 0
    ? (ceiling.value === 1 ? 3 : ceiling.value - 1)
    : Math.max(1, Math.min(3, ceiling.value + by))
  if (index === 1) paused.value = !paused.value
  if (index === 2) sound.value = !sound.value
  focusAction()
}
function handleKey(event) {
  if (event.altKey || event.ctrlKey || event.metaKey) return
  const key = event.key.toLowerCase()
  if (event.repeat && ['s', 'g', 'p', 'm', 'r', 'escape', 'enter', ' '].includes(key)) {
    event.preventDefault()
    return
  }
  if (key === 's') panel.value === 'settings' ? back() : open('settings')
  else if (key === 'g') emit('jump', 'live')
  else if (key === 'r' && panel.value !== 'settings') inHistory.value ? back() : open('runs')
  else if (key === 'p' && !inHistory.value && panel.value !== 'detail') paused.value = !paused.value
  else if (key === 'm' && !inHistory.value && panel.value !== 'detail') sound.value = !sound.value
  else if (key === 'escape' && panel.value !== 'workers') back()
  else if (key === 'arrowup' || key === 'arrowdown') move(key === 'arrowup' ? -1 : 1)
  else if (inHistory.value && (key === 'home' || key === 'end')) selectRun(key === 'home' ? 0 : RUNS.length - 1)
  else if (panel.value === 'runs' && (key === 'pageup' || key === 'pagedown')) changePage(key === 'pageup' ? -1 : 1)
  else if (key === 'arrowleft' || key === 'arrowright') {
    const by = key === 'arrowleft' ? -1 : 1
    if (panel.value === 'settings') {
      if (!event.repeat) adjust(setting.value, by)
    } else if (panel.value === 'runs') changePage(by)
    else move(by)
  } else return
  event.preventDefault()
}
</script>

<template>
  <section ref="screen" class="vt" aria-label="runfob safe graphics preview" @keydown="handleKey">
    <div class="terminal">
      <div>
        <div class="ends"><span><strong>runfob</strong> / safe graphics</span><span class="online">GitHub online</span></div>
        <div class="rule" aria-hidden="true">{{ '='.repeat(80) }}</div>
        <div class="ends"><span>orchard/api [private]</span><span>USB / keep connected</span></div>
      </div>

      <div v-if="panel === 'workers'" class="workspace">
        <div class="monitor">
          <div class="meter"><span>CPU</span><span class="bar" aria-hidden="true">[########............]</span><span>41% of 8 CPUs</span></div>
          <div class="network">Down <span>19.7 MB/s</span></div>
          <div class="meter"><span>RAM</span><span class="bar" aria-hidden="true">[###########.........]</span><span>7.6 / 16 GiB free</span></div>
          <div class="network">Up <span>4.8 MB/s</span></div>
        </div>
        <div class="roster">
          <div class="ends">
            <strong>WORKERS</strong>
            <span aria-live="polite">{{ 2 - draining }} busy / {{ capacity - 2 }} idle / {{ draining }} draining</span>
          </div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <div class="worker headings" aria-hidden="true">
            <span>ID</span><span>State</span><span>Job</span><span>CPU</span><span>Memory</span><span>Time</span>
          </div>
          <button v-for="(row, i) in workers" :key="row.name" class="worker line"
            :class="{ current: selected === i }"
            :data-initial-focus="selected === i ? '' : undefined"
            @focus="selected = i" @click="selected = i; open('detail')">
            <span>{{ row.name }}</span><span>{{ row.state }}</span><span>{{ row.task }}</span>
            <span>{{ row.cpu }}</span><span>{{ row.memory }}</span><span>{{ row.elapsed }}</span>
          </button>
        </div>
        <div>
          <div class="info"><span>Capacity</span><span>{{ capacity }} online / {{ target }} requested / RAM allows 3</span></div>
          <div class="info"><span>This boot</span><span>{{ totals.total }} runs / {{ totals.rate }}% passed<span class="wide"> / {{ formatTime(totals.median) }} median</span></span></div>
          <div class="info"><span>Toolkits</span><span>Node.js, Python, Rust</span></div>
          <div class="info"><span>Sound</span><span>{{ sound ? 'on' : 'off' }}</span></div>
        </div>
      </div>

      <div v-else-if="panel === 'detail'" class="workspace">
        <div aria-live="polite">
          <div class="ends"><strong>{{ worker.name }} / {{ worker.state }}</strong><span>Worker {{ selected + 1 }} of 3</span></div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <div class="info"><span>Job</span><span>{{ worker.task }}</span></div>
          <div class="info"><span>Workflow</span><span>{{ worker.workflow }}</span></div>
          <div class="info"><span>Branch</span><span>{{ worker.branch }}</span></div>
          <div class="info"><span>Elapsed</span><span>{{ worker.elapsed }}</span></div>
          <div class="info"><span>CPU</span><span>{{ worker.cpu }}<template v-if="worker.cpu !== '-'"> (100% = one CPU)</template></span></div>
          <div class="info"><span>Memory</span><span>{{ worker.memory }}</span></div>
          <div class="info"><span>Status</span><span>{{ worker.note }}</span></div>
        </div>
        <p v-if="worker.state === 'draining'">This worker will stop when its current job finishes.</p>
        <div class="ends">
          <button @click="move(-1)">[Left] Previous</button>
          <button @click="move(1)">[Right] Next</button>
        </div>
      </div>

      <div v-else-if="panel === 'runs'" class="workspace history">
        <div>
          <div class="ends"><strong>RUNS / THIS BOOT</strong><span>{{ totals.total }} runs / {{ totals.rate }}% passed</span></div>
          <div class="ends tally">
            <span>{{ totals.passed }} passed / {{ totals.failed }} failed / {{ totals.canceled }} canceled</span>
            <span>{{ formatTime(totals.median) }} median / {{ formatTime(totals.seconds) }} total</span>
          </div>
        </div>
        <div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <div class="past headings" aria-hidden="true">
            <span>Run</span><span>Result</span><span>Job</span><span>Slot</span><span>Started</span><span>Time</span>
          </div>
          <button v-for="(row, i) in visibleRuns" :key="row.id" class="past line"
            :class="{ current: runIndex === pageStart + i }"
            :data-initial-focus="runIndex === pageStart + i ? '' : undefined"
            @focus="runIndex = pageStart + i" @click="runIndex = pageStart + i; open('run')">
            <span>#{{ row.id }}</span><span :class="row.result">{{ row.result }}</span><span>{{ row.job }}</span>
            <span>{{ row.slot }}</span><span>{{ row.start }}</span><span>{{ formatTime(row.seconds) }}</span>
          </button>
        </div>
        <div class="ends pager">
          <button @click="changePage(-1)">[Left] Prev</button>
          <span aria-live="polite">Page {{ page + 1 }} / {{ pageCount }}</span>
          <button @click="changePage(1)">[Right] Next</button>
        </div>
      </div>

      <div v-else-if="panel === 'run'" class="workspace history">
        <div aria-live="polite">
          <div class="ends">
            <strong>#{{ run.id }} / {{ run.job }}</strong>
            <span :class="run.result">{{ run.result }} / {{ formatTime(run.seconds) }}</span>
          </div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <div class="info"><span>Workflow</span><span>{{ run.workflow }} / {{ run.ref }} / {{ run.commit }}</span></div>
          <div class="info"><span>Started</span><span>{{ run.start }} / worker-{{ run.slot }}</span></div>
          <div class="info"><span>CPU</span><span>{{ run.cpu }}% mean of one CPU</span></div>
          <div class="info"><span>Peak RAM</span><span>{{ run.peak }} GiB</span></div>
          <div class="info"><span>Network</span><span>{{ run.download }} MiB down / {{ run.upload }} MiB up</span></div>
        </div>
        <div>
          <div class="step headings"><span>Step</span><span>Result</span><span>Time</span></div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <div v-for="step in run.steps" :key="step.name" class="step">
            <span>{{ step.name }}</span><span :class="step.result">{{ step.result }}</span><span>{{ formatTime(step.seconds) }}</span>
          </div>
        </div>
        <div class="ends pager">
          <button @click="move(-1)">[Left] Prev</button>
          <span>Run {{ runIndex + 1 }} / {{ totals.total }}</span>
          <button @click="move(1)">[Right] Next</button>
        </div>
      </div>

      <div v-else class="workspace">
        <div>
          <div class="ends"><strong>SETTINGS</strong><span>Session only</span></div>
          <div class="rule" aria-hidden="true">{{ rule }}</div>
          <button v-for="(row, i) in settings" :key="row.name" class="setting line"
            :class="{ current: setting === i }" :data-initial-focus="setting === i ? '' : undefined"
            @focus="setting = i" @click="adjust(i)">
            <span>{{ row.name }}</span><span>[ {{ row.value }} ]</span>
          </button>
        </div>
        <div aria-live="polite">
          <div class="info"><span>Capacity</span><span>{{ capacity }} online / {{ target }} requested / {{ draining }} draining</span></div>
          <div class="info"><span>Limit</span><span>3 workers with the available RAM</span></div>
        </div>
        <p>Changes apply now. Active jobs finish before workers stop.</p>
      </div>

      <div>
        <div class="rule" aria-hidden="true">{{ rule }}</div>
        <div class="commands">
          <span v-if="panel === 'workers'">[Up/Down] Select <span>[Enter] Open</span></span>
          <button v-else :data-initial-focus="panel === 'detail' || panel === 'run' ? '' : undefined" @click="back">[Esc] Back</button>
          <span v-if="panel === 'runs'">[Up/Down] Select <span>[Enter] Open</span></span>
          <button v-if="panel === 'workers' || panel === 'detail'" aria-keyshortcuts="R" @click="open('runs')">[R] Runs</button>
          <span v-if="panel === 'settings'">[Up/Down] Select <span>[Left/Right] Change</span></span>
          <button v-else @click="open('settings')">[S] Settings</button>
          <button aria-label="[G] GUI preview" @click="emit('jump', 'live')">[G] GUI<span class="wide"> preview</span></button>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.vt { container-type: inline-size; background: #211f1e; color: #fff5e7; --amber: #f6bd63; --faint: #c1b9af }
.terminal {
  --row: 1.35em;
  font: 400 clamp(14px, 1.72cqw, 18px)/1.35 'IBM Plex Mono', monospace;
  width: min(80ch, 92%);
  min-height: max(590px, 27em, 24 * var(--row) + 52px);
  margin: 0 auto;
  padding-block: 26px;
  display: grid;
  grid-template-rows: auto 1fr auto;
  grid-template-columns: minmax(0, 1fr);
}
.terminal strong, .terminal .bar, .terminal button { color: var(--amber) }
.terminal .online { color: #a8d7b1 }
.terminal button { border: 0; border-radius: 0; padding: 0; font: inherit; background: none; min-height: max(44px, 2 * var(--row)) }
.terminal button:hover { color: #fff5e7; text-decoration: underline; text-underline-offset: .15em }
.terminal button:focus-visible { outline: 2px solid #fff5e7; outline-offset: -2px }
.rule { white-space: nowrap; overflow: hidden; color: var(--faint); height: var(--row) }
.ends, .commands { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 0 2ch }
.workspace { display: flex; flex-direction: column; justify-content: space-evenly; gap: .75em; padding: var(--row) 0 }
.monitor { display: grid; grid-template-columns: 1fr auto; column-gap: 2ch }
.meter { display: grid; grid-template-columns: 6ch 25ch 1fr }
.network, .commands > span { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 0 2ch }
.worker, .setting, .past { width: 100%; text-align: left; align-items: center; display: grid; padding: 0 2ch 0 4ch }
.worker { grid-template-columns: 17% 17% 28% 10% 18% 10% }
.worker > :last-child, .past > :last-child, .step > :last-child { text-align: right }
.history { padding: .5em 0; gap: .5em }
.tally { margin-top: .5em }
.past { grid-template-columns: 9ch 12ch 1fr 7ch 11ch 6ch }
.step { display: grid; grid-template-columns: 1fr 12ch 6ch; column-gap: 1ch }
.history .passed { color: #a8d7b1 }
.history .failed { color: #ff855f }
.history .canceled { color: var(--amber) }
.history .current > span { color: inherit }
.headings, .info > :first-child { color: var(--faint) }
.terminal .line { position: relative; padding-inline: 4ch 2ch; color: inherit }
.terminal .current { background: var(--amber); color: #211f1e; font-weight: 500; outline-color: #211f1e }
.current::before { content: '>'; position: absolute; left: 1ch }
.info { display: grid; grid-template-columns: 14ch 1fr }
.setting { grid-template-columns: 1fr auto }
@container (max-width: 780px) {
  .terminal { padding-block: 22px }
  .worker { grid-template-columns: 19% 16% 29% 10% 16% 10% }
  .info { grid-template-columns: 11ch 1fr }
}
@container (max-width: 640px) {
  .terminal { min-height: 580px; font-size: 14px }
  .monitor { display: flex; flex-wrap: wrap; gap: .35em 2ch; justify-content: space-between }
  .meter { order: -1; flex-basis: 100%; grid-template-columns: 4ch 1fr auto }
  .bar { overflow: hidden; white-space: nowrap }
  .headings:not(.step) { display: none }
  .worker, .past { grid-template-columns: 1fr auto; gap: .2em 1ch }
  :is(.worker,.past) > :nth-child(4), :is(.worker,.past) > :nth-child(5) { display: none }
  :is(.worker,.past) > :nth-child(2) { text-align: right }
  .step { grid-template-columns: 1fr 9ch 5ch }
  .pager { column-gap: 1ch }
  .terminal .line { padding: .55em 1ch .55em 3ch }
  .commands { justify-content: space-around }
  .commands > span { order: -1; flex-basis: 100%; justify-content: center; margin-block: .35em }
  .workspace { gap: 1.1em }
}
@container (max-width: 405px) {
  .terminal { padding-block: 14px }
  .wide { display: none }
  .commands { column-gap: 1ch }
  .bar { display: none }
  .meter { grid-template-columns: 1fr auto }
  .network { column-gap: 1ch }
  .monitor { column-gap: 1ch }
  .info { grid-template-columns: 10ch 1fr }
  .ends { row-gap: .2em }
  .workspace { gap: .9em }
  .history { gap: .55em }
  .pager > span { order: -1; flex-basis: 100%; text-align: center }
}
</style>
