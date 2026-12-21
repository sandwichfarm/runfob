<script setup>
import { computed, nextTick, onBeforeUnmount, ref } from 'vue'

const emit = defineEmits(['jump'])
const entries = [
  { id: 'usb', title: 'Run from USB', hint: 'Keep the drive connected while jobs run.' },
  { id: 'safe', title: 'Run from USB (safe graphics)', hint: 'Use the text console if graphics fail.' },
  { id: 'ram', title: 'Run from memory', hint: 'Wait for permission before unplugging the drive.' }
]
const screen = ref()
const stage = ref('menu')
const selected = ref(0)
const choice = computed(() => entries[selected.value])
const ram = computed(() => choice.value.id === 'ram')
const checks = computed(() => [
  ['Hardware', '8 CPUs / 16 GiB RAM'],
  ['Toolkits', 'Node.js, Python, Rust verified'],
  ['Network', 'Ethernet / DNS / clock / TLS'],
  ['GitHub', 'orchard/api (private)'],
  ...(ram.value ? [
    ['Memory', '13 GiB available / 8 GiB required'],
    ['Copy', '3 GiB copied and verified'],
    ['USB', 'All files closed / drive detached']
  ] : []),
  ['Capacity', ram.value ? '2 workers / limited by RAM' : '3 workers / limited by RAM']
])
const completed = ref(0)
const countdown = ref(0)
let timer
function stopTimer() {
  clearTimeout(timer)
  countdown.value = 0
}
onBeforeUnmount(stopTimer)

function focusAction() {
  nextTick(() => screen.value?.querySelector('[data-initial-focus]')?.focus({ preventScroll: true }))
}
function show(next, transferFocus = true) {
  stopTimer()
  stage.value = next
  if (transferFocus) focusAction()
}
function choose(index, lowMemory = false) {
  selected.value = index
  show(lowMemory ? 'short' : 'unlock')
}
function startDefault() {
  if (countdown.value) return stopTimer()
  selected.value = 0
  countdown.value = 5
  function tick() {
    if (--countdown.value === 0) show('unlock', screen.value?.contains(document.activeElement))
    else timer = setTimeout(tick, 1000)
  }
  timer = setTimeout(tick, 1000)
}
function unlock() {
  completed.value = 0
  show('checks')
  function tick() {
    if (++completed.value === checks.value.length) show('ready', screen.value?.contains(document.activeElement))
    else timer = setTimeout(tick, 375)
  }
  timer = setTimeout(tick, 375)
}
function finishChecks() {
  completed.value = checks.value.length
  show('ready')
}
function openDashboard() {
  const mode = choice.value.id
  emit('jump', mode === 'safe' ? 'safe' : 'live', mode)
}
function handleKey(event) {
  if (event.altKey || event.ctrlKey || event.metaKey) return
  if (event.key === 'Escape') {
    event.preventDefault()
    show('menu')
  } else if (stage.value === 'menu' && ['ArrowDown', 'ArrowUp'].includes(event.key)) {
    event.preventDefault()
    stopTimer()
    const n = entries.length
    selected.value = (selected.value + (event.key === 'ArrowDown' ? 1 : -1) + n) % n
    focusAction()
  } else if (event.repeat && ['Enter', ' '].includes(event.key)) event.preventDefault()
}
</script>

<template>
  <section ref="screen" class="boot-screen" aria-label="runfob boot preview" @keydown="handleKey">
    <div v-if="stage === 'menu'" class="firmware">
      <div class="ends"><span>runfob</span><span>UEFI / x86_64</span></div>
      <div class="chooser">
        <h2>Boot menu</h2>
        <div role="group" aria-label="Boot mode">
          <button v-for="(entry, index) in entries" :key="entry.id" class="entry"
            :class="{ selected: selected === index }"
            :data-initial-focus="selected === index ? '' : undefined"
            @focus="stopTimer(); selected = index" @click="choose(index)">
            <span aria-hidden="true">{{ selected === index ? '>' : '' }}</span>
            <span>{{ entry.title }}</span>
            <span v-if="index === 0" class="default">default</span>
          </button>
        </div>
        <p aria-live="polite">{{ choice.hint }}</p>
      </div>
      <div class="ends shortcuts">
        <span>↑ ↓ Select &nbsp; Enter Boot</span>
        <div>
          <button @click="startDefault">{{ countdown ? 'Cancel boot (' + countdown + 's)' : 'Try 5s timeout' }}</button>
          <button @click="choose(2, true)">Low RAM example</button>
        </div>
      </div>
    </div>

    <div v-else class="console" :class="{ basic: choice.id === 'safe' }">
      <div class="ends">
        <span class="brand"><img v-if="choice.id !== 'safe'" src="/brand/runfob.svg" alt="" width="40" height="40">runfob</span>
        <span>{{ choice.title }}</span>
      </div>

      <div v-if="stage === 'short'" class="prompt">
        <span class="status warning">Memory check / 2 GiB short</span>
        <h2>Keep the drive connected</h2>
        <p>Only 6 GiB is available. Memory mode needs 8 GiB for these images, the host and one job.</p>
        <div class="budgets">
          <span>3 GiB images</span><span>1 GiB reserve</span><span>4 GiB job</span>
        </div>
        <button data-initial-focus class="advance" @click="choose(0)">Run from USB <span>Enter</span></button>
      </div>

      <div v-else-if="stage === 'unlock'" class="prompt">
        <span class="status">OS verified{{ ram ? ' / Memory check passed' : '' }}</span>
        <h2>Unlock your drive</h2>
        <p>Use the passphrase you chose during setup to unlock your settings and GitHub credentials.</p>
        <div class="sample">
          <span role="img" aria-label="Masked example passphrase">{{ choice.id === 'safe' ? '************' : '••••••••••••' }}</span>
          <span>Example only</span>
        </div>
        <button data-initial-focus class="advance" @click="unlock">Unlock example <span>Enter</span></button>
      </div>

      <div v-else class="prompt discovery">
        <h2 aria-live="polite">{{ stage === 'checks' ? 'Starting workers' : ram ? 'Safe to remove the USB' : 'Keep the USB connected' }}</h2>
        <p v-if="stage === 'ready'">{{ ram ? 'Running from memory. Changes last for this session.' : 'Workers read tools from the drive while jobs run.' }}</p>
        <p v-else>Keep the drive connected until checks finish.</p>
        <div class="checks">
          <div v-for="([name, detail], i) in checks" :key="name" :class="{ pending: i >= completed }">
            <span aria-hidden="true">{{ i < completed ? 'ok' : '..' }}</span>
            <span>{{ name }}</span>
            <span>{{ i < completed ? detail : i === completed ? 'Checking...' : 'Waiting' }}</span>
          </div>
        </div>
        <button v-if="stage === 'checks'" data-initial-focus class="advance" @click="finishChecks">Finish checks <span>Enter</span></button>
        <button v-else data-initial-focus class="advance" @click="openDashboard">View dashboard <span>Enter</span></button>
      </div>

      <div class="ends">
        <button class="back" @click="show('menu')">Esc &nbsp; Boot menu</button>
        <span>{{ stage === 'unlock' ? 'US keyboard' : 'Debian 13' }}</span>
      </div>
    </div>
  </section>
</template>

<style scoped>
.boot-screen {
  --paper: #fff5e7;
  --dim: #c1b9af;
  --gold: #f6bd63;
  --ash: #211f1e;
  container-type: inline-size;
  background: var(--ash);
  color: var(--paper);
  font: 400 16px/1.45 'IBM Plex Mono', monospace;
}
.boot-screen button { border: 0; padding: 0; font: inherit; color: inherit; background: transparent }
.boot-screen button:focus-visible { outline: 2px solid var(--paper); outline-offset: 3px }
.firmware, .console {
  display: grid;
  grid-template-rows: auto 1fr auto;
  gap: 1.5em;
  min-height: clamp(590px, 53cqw, 658px);
  padding: clamp(20px, 3cqw, 38px) clamp(18px, 4cqw, 48px);
}
.firmware { background: #191817; font-size: clamp(15px, 1.55cqw, 19px) }
.ends, .shortcuts > div, .budgets {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px 24px;
  flex-wrap: wrap;
  color: var(--dim);
  font-size: clamp(13px, 1.3cqw, 16px);
}
.firmware .ends:first-child span:first-child { color: var(--paper); font-size: 1.18em }
.chooser, .prompt { width: min(100%, 55ch); place-self: center }
.chooser h2 { font: inherit; letter-spacing: 0; margin: 0 0 1.4em 3ch; color: var(--dim) }
.entry { display: grid; grid-template-columns: 2ch 1fr auto; text-align: left; width: 100%; align-items: center }
.firmware .entry { padding: .55em 1ch; min-height: 46px }
.entry:hover { background: #3d3935 }
.firmware .selected { color: #171411; background: var(--gold); font-weight: 500 }
.default { font-size: .82em; padding-inline: 1ch }
.chooser p { font-size: .85em; margin: 1.7em 0 0 3.5ch; color: var(--dim); min-height: 2.9em }
.ends button { min-height: 44px; text-decoration: underline; text-underline-offset: .3em }
.ends button:hover { color: var(--gold) }
.brand { display: flex; align-items: center; gap: .34em; font: 650 28px/1 'Space Grotesk Variable', sans-serif; letter-spacing: -.055em; color: var(--paper) }
.prompt { width: min(100%, 528px) }
.status { color: var(--gold); font-size: .9em }
.warning { color: #ff855f }
.prompt h2 { font: 580 clamp(31px, 3.8cqw, 46px)/1.07 'Space Grotesk Variable', sans-serif; letter-spacing: -.045em; margin: .25em 0 .33em }
.prompt p { color: var(--dim); font: 400 clamp(16px, 1.53cqw, 18px)/1.45 'IBM Plex Sans Variable', sans-serif }
.sample, .budgets, .checks { margin: 1.7em 0 1em; font-size: clamp(13px, 1.35cqw, 16px) }
.sample, .advance { display: flex; align-items: center; justify-content: space-between; gap: .5em; border-radius: 6px }
.sample { padding: .85em 1.15em; border: 1px solid #6c625a; background: #181615 }
.sample span:first-child { font-size: 1.25em; letter-spacing: .13em; color: var(--paper) }
.sample span:last-child { color: var(--dim); font-size: .85em }
.console .advance { padding: .87em 1.15em; width: 100%; color: #171411; background: var(--gold); font-weight: 500 }
.advance span { font-size: .85em }
.console .advance:hover { background: #ffce81 }
.discovery h2 { font-size: clamp(28px, 3.4cqw, 40px) }
.checks { display: grid; gap: .38em; margin: 1.3em 0 }
.checks > div { display: grid; grid-template-columns: 4ch 11ch 1fr }
.checks > div span:first-child { color: var(--gold) }
.checks > div span:nth-child(2), .checks .pending { color: var(--dim) }
.basic .brand, .basic h2, .basic p { font: inherit; letter-spacing: normal }
.basic .brand, .basic h2 { color: var(--gold); font-weight: 500 }
.basic h2 { margin: 1em 0 }
.basic .sample, .basic .advance { border-radius: 0 }
@container (max-width: 600px) {
  .firmware, .console { gap: 1.1em }
  .shortcuts { justify-content: center; gap: .75em; text-align: center }
  .shortcuts > div { justify-content: center; column-gap: 16px }
  .console .ends:first-child { gap: 16px; align-items: flex-start }
  .console .ends:first-child > :last-child { flex: 1; text-align: right }
  .checks > div { grid-template-columns: 3ch 9ch 1fr }
  .sample span:first-child { letter-spacing: .03em }
  .budgets { display: grid; gap: .25em }
}
@container (max-width: 400px) {
  .firmware { font-size: 14px }
  .firmware .entry { padding: .8em .4ch }
  .chooser h2, .chooser p { margin-left: .4ch }
  .default { padding-right: 0 }
  .brand { font-size: 22px }
  .brand img { width: 31px; height: 31px }
  .console .advance, .sample { padding-inline: .75em }
}
</style>
