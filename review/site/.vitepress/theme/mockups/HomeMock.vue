<script setup>
import { computed, nextTick, onBeforeUnmount, ref } from 'vue'

const emit = defineEmits(['jump'])
const shells = [
  { label: 'macOS', command: '# curl -fsSL https://runfob.sandwich.farm/get | sh' },
  { label: 'Linux', command: '# wget -qO- https://runfob.sandwich.farm/get | sh' },
  { label: 'Windows', command: '# curl.exe -fsSL https://runfob.sandwich.farm/ps | pwsh -' }
]
const selected = ref(0)
const installLine = computed(() => shells[selected.value].command)
const example = ref()
const copyState = ref('')
const github = ref()
const showAccess = ref(false)
let timer

const planning = ref(false)
const planButton = ref()
const planTitle = ref()
// Use the same example bundles and units as the setup preview.
const toolkits = [
  { id: 'node24', name: 'Node.js', version: '24 LTS', mib: 212 },
  { id: 'python313', name: 'Python', version: '3.13', mib: 144 },
  { id: 'rust199', name: 'Rust', version: '1.99', mib: 452 },
  { id: 'native', name: 'Native builds', version: 'GCC 14', mib: 328 }
]
const included = ref(['node24', 'python313', 'rust199'])
const delivery = ref('preload')
const cap = ref(0)
const chosen = computed(() => toolkits.filter(tool => included.value.includes(tool.id)))
const toolkitMiB = computed(() => chosen.value.reduce((sum, tool) => sum + tool.mib, 256))
const bootMiB = computed(() => delivery.value === 'fetch' ? toolkitMiB.value : 0)
const driveMiB = computed(() => 704 + toolkitMiB.value - bootMiB.value)
const size = n => n < 1024 ? n + ' MiB' : (n / 1024).toFixed(2) + ' GiB'

async function showPlanner(open) {
  planning.value = open
  await nextTick()
  const target = open ? planTitle.value : planButton.value
  target?.focus({ preventScroll: true })
  if (target?.getBoundingClientRect().top < 0) target.scrollIntoView({ block: 'center' })
}

function previewPlan() {
  emit('jump', 'setup', {
    tools: chosen.value.map(tool => tool.id),
    delivery: delivery.value,
    cap: cap.value
  })
}

function focusChoice(event) {
  // WebKit can leave focus outside the planner after a pointer selection.
  if (event.target instanceof HTMLInputElement) event.target.focus({ preventScroll: true })
}

function chooseShell(index) {
  selected.value = index
  clearTimeout(timer)
  copyState.value = ''
}

async function copyExample() {
  const line = installLine.value
  clearTimeout(timer)
  try {
    await navigator.clipboard.writeText(line)
    if (line !== installLine.value) return
    copyState.value = 'copied'
    timer = setTimeout(() => { copyState.value = '' }, 3000)
  } catch {
    if (!example.value || line !== installLine.value) return
    const range = document.createRange()
    range.selectNodeContents(example.value)
    const selection = window.getSelection()
    selection?.removeAllRanges()
    selection?.addRange(range)
    copyState.value = selection?.toString() === line ? 'selected' : 'manual'
  }
}

function setAccess(open) {
  showAccess.value = open
  github.value?.focus({ preventScroll: true })
}
onBeforeUnmount(() => clearTimeout(timer))
</script>

<template>
  <div class="rf-home">
    <div class="rf-sheet">
      <div class="rf-top">
        <div class="rf-lockup">
          <img src="/brand/runfob.svg" alt="" width="34" height="34">
          <span>runfob</span>
        </div>
        <nav class="rf-nav" aria-label="runfob website">
          <button type="button" @click="emit('jump','docs')">Docs</button>
          <div class="rf-access" @keydown.esc.stop="setAccess(false)" @focusout="!$event.currentTarget.contains($event.relatedTarget) && (showAccess = false)">
            <button type="button" ref="github" :aria-expanded="showAccess" @mousedown.prevent @click="setAccess(!showAccess)">
              GitHub
              <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true">
                <path d="M3 13 13 3M5 3h8v8"/>
              </svg>
            </button>
            <div v-if="showAccess" class="rf-note" tabindex="-1">
              <strong>sandwichfarm/runfob</strong>
              <p>At launch, this link opens the source, releases and issue tracker on GitHub.</p>
              <button type="button" @mousedown.prevent @click="setAccess(false)">Close</button>
            </div>
          </div>
          <button type="button" class="rf-try" ref="planButton" @click="showPlanner(!planning)">
            {{ planning ? 'Back' : 'Plan USB' }}
            <svg width="17" height="17" viewBox="0 0 20 20" aria-hidden="true" :class="{ 'rf-reverse': planning }">
              <path d="M3 10h14m-6-6 6 6-6 6"/>
            </svg>
          </button>
        </nav>
      </div>
      <div v-if="planning" class="rf-plan" @keydown.esc.stop="showPlanner(false)">
        <div class="rf-options" @click="focusChoice">
          <h2 tabindex="-1" ref="planTitle">Plan your USB<span>.</span></h2>
          <p>These choices stay in this tab. The browser never accesses your drive.</p>
          <fieldset>
            <legend>Optional toolkits</legend>
            <div class="rf-kits">
              <label v-for="tool in toolkits" :key="tool.id">
                <input type="checkbox" v-model="included" :value="tool.id">
                <span>
                  <svg width="18" height="18" viewBox="0 0 18 18" aria-hidden="true">
                    <rect x="1" y="1" width="16" height="16" rx="4"/>
                    <path d="m5 9 2.5 2.5L13 6"/>
                  </svg>
                  {{ tool.name }}
                  <small>{{ tool.version }}</small>
                </span>
              </label>
            </div>
          </fieldset>
          <fieldset>
            <legend>Tool delivery</legend>
            <div class="rf-segments">
              <label v-for="option in [['preload','Preload on USB'],['fetch','Download at boot']]" :key="option[0]">
                <input type="radio" name="rf-delivery" v-model="delivery" :value="option[0]">
                <span>{{ option[1] }}</span>
              </label>
            </div>
          </fieldset>
          <fieldset>
            <legend>Worker limit</legend>
            <div class="rf-segments">
              <label v-for="limit in [0,1,2,4]" :key="limit">
                <input type="radio" name="rf-limit" v-model="cap" :value="limit">
                <span>{{ limit || 'Auto' }}</span>
              </label>
            </div>
          </fieldset>
        </div>
        <div class="rf-summary">
          <div class="rf-summary-title">
            <svg width="21" height="21" viewBox="0 0 20 20" aria-hidden="true">
              <rect x="5" y="7" width="10" height="11" rx="2"/><path d="M7 7V2h6v5m-4-3v1m2-1v1m-2 9h2"/>
            </svg>
            Estimated size
          </div>
          <div aria-live="polite" aria-atomic="true">
            <dl class="rf-sizes">
              <div><dt>On USB</dt><dd>{{ size(driveMiB) }}</dd></div>
              <div><dt>Download per boot</dt><dd>{{ size(bootMiB) }}</dd></div>
            </dl>
            <div class="rf-meter" aria-hidden="true">
              <i :style="{ flexGrow: driveMiB }"></i><i v-if="bootMiB" :style="{ flexGrow: bootMiB }"></i>
            </div>
            <p>{{ cap ? 'Up to ' + cap + (cap === 1 ? ' worker' : ' workers') + ', if resources allow.' : 'Worker count depends on available CPU and RAM.' }}</p>
          </div>
          <div class="rf-handoff">
            <strong>Why finish in the CLI?</strong>
            <p>The CLI uses direct disk access to write and verify a bootable USB. It asks before erasing the drive.</p>
          </div>
          <button class="rf-continue" type="button" @click="previewPlan">
            Preview in CLI
            <svg width="19" height="19" viewBox="0 0 20 20" aria-hidden="true"><path d="M3 10h14m-6-6 6 6-6 6"/></svg>
          </button>
        </div>
      </div>
      <div v-else class="rf-hero">
        <div class="rf-pitch">
          <h2>GitHub Actions<br>from a USB drive<span>.</span></h2>
          <p>Boot a spare PC from your own USB drive. Unlock runfob to start self-hosted runners for trusted jobs in private repos.</p>
        </div>
        <figure class="rf-art">
          <div class="rf-paper" aria-hidden="true"></div>
          <img src="/runfob/drive.png" width="640" height="640" alt="An orange USB drive on a keyring, illustrating the portable runfob system.">
          <figcaption>Use your own USB drive</figcaption>
        </figure>
        <div class="rf-installer">
          <div class="rf-tools">
            <div class="rf-shells" role="group" aria-label="Choose your setup computer">
              <button v-for="(shell, index) in shells" :key="shell.label" type="button" :aria-pressed="selected === index" @click="chooseShell(index)">
                {{ shell.label }}
              </button>
            </div>
            <span>{{ selected === 2 ? 'PowerShell 7' : 'Shell' }}</span>
          </div>
          <div class="rf-terminal">
            <code ref="example"><span>{{ installLine[0] }}</span>{{ installLine.slice(1) }}</code>
            <button type="button" class="rf-copy" aria-label="Copy example command" title="Copy example command" @click="copyExample">
              <svg width="19" height="19" viewBox="0 0 20 20" aria-hidden="true">
                <path v-if="copyState === 'copied'" d="m3 10 5 5 9-10"/>
                <g v-else>
                  <path d="M5 13H3V3h10v2"/><rect x="7" y="7" width="10" height="10" rx="1.5"/>
                </g>
              </svg>
            </button>
          </div>
          <div aria-live="polite" class="rf-hint">
            <template v-if="copyState === 'copied'">Example copied. The installer isn’t live yet.</template>
            <template v-else-if="copyState === 'selected'">Example selected. Press Ctrl+C or ⌘C to copy.</template>
            <template v-else-if="copyState === 'manual'">Select and copy the example manually.</template>
            <template v-else>Example only. The command is disabled in this preview.</template>
          </div>
        </div>
      </div>
      <div class="rf-bottom">
        <div><svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true"><rect x="2" y="3" width="16" height="11" rx="1.5"/><path d="M7 17h6m-3 0v-3"/></svg>x86-64 UEFI PC</div>
        <div><svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true"><path d="M3 5h14v10H3zM6 5V3m4 2V3m4 2V3M6 17v-2m4 2v-2m4 2v-2M6 9h8m-8 3h4"/></svg>USB or RAM boot</div>
        <div><svg width="18" height="18" viewBox="0 0 20 20" aria-hidden="true"><circle cx="10" cy="10" r="8"/><ellipse cx="10" cy="10" rx="3.5" ry="8"/><path d="M2 10h16"/></svg>Internet required</div>
        <span>by sandwich.farm</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.rf-home {
  --ink:#211f1e;
  --quiet:#615b54;
  --signal:#ef4c24;
  --action:#a63a1e;
  --rule:#ded8ce;
  --display:'Space Grotesk Variable','IBM Plex Sans Variable',sans-serif;
  --type:'IBM Plex Mono',ui-monospace,monospace;
  background:#fffaf2;
  color:var(--ink);
  font:450 16px/1.48 'IBM Plex Sans Variable',system-ui,sans-serif;
  container:runfob-home / inline-size;
  isolation:isolate;
}
.rf-sheet { padding-inline:5.25cqi }
.rf-home h2,.rf-home p,.rf-home figure { margin:0 }
.rf-home button {
  display:inline-flex;
  align-items:center;
  justify-content:center;
  border:0;
  color:inherit;
  background:transparent;
  padding:0;
  gap:6px;
  min-height:40px;
  font:inherit;
  cursor:pointer;
}
.rf-home button:hover { color:var(--action) }
.rf-home :focus-visible { outline:3px solid var(--action);outline-offset:3px }
.rf-home ::selection { background:#ffd0af;color:#211f1e }
.rf-home svg { fill:none;stroke:currentColor;stroke-width:1.55;stroke-linecap:round;stroke-linejoin:round;flex-shrink:0 }
.rf-top,.rf-nav,.rf-lockup,.rf-tools,.rf-shells,.rf-terminal,.rf-bottom,.rf-bottom div {
  display:flex;
  align-items:center;
}
.rf-top { height:clamp(72px,7.3cqi,88px);gap:22px;border-bottom:1px solid var(--rule);position:relative;z-index:2 }
.rf-lockup { gap:8px;font:700 26px/1 var(--display);letter-spacing:-.055em }
.rf-lockup span { padding-bottom:1px }
.rf-nav { gap:clamp(16px,2.4cqi,32px);font-size:15px;font-weight:550;margin-left:auto }
.rf-home .rf-try { padding:0 16px;gap:13px;border-radius:6px;color:#fffbf6;background:var(--ink) }
.rf-home .rf-try:hover { color:#fff;background:var(--action) }
.rf-access { position:relative }
.rf-note {
  position:absolute;
  right:0;
  top:calc(100% + 9px);
  width:270px;
  padding:20px 20px 8px;
  border:1px solid var(--rule);
  border-radius:8px;
  background:#fffefa;
  box-shadow:0 14px 40px #4f39231c;
  text-align:left;
}
.rf-note strong { font:500 14px var(--type) }
.rf-note p { color:var(--quiet);font-size:14px;font-weight:420;margin-top:8px }
.rf-note button { color:var(--action);font-size:14px;text-decoration:underline;text-underline-offset:3px }
.rf-reverse { order:-1; transform:rotate(180deg) }
.rf-plan {
  display:grid;
  grid-template-columns:1.13fr 1fr;
  align-items:center;
  gap:6cqi;
  padding-block:clamp(28px,3.3cqi,42px);
  min-height:clamp(440px,41.25cqi,512px);
}
.rf-options h2 {
  font:700 clamp(38px,4.55cqi,55px)/1.04 var(--display);
  letter-spacing:-.06em;
  outline:none;
}
.rf-options h2 span { color:var(--signal) }
.rf-options p { color:var(--quiet);margin-top:10px;font-size:15px }
.rf-options fieldset { margin:20px 0 0;padding:0;min-width:0;border:0 }
.rf-options legend { margin-bottom:8px;padding:0;font:650 16px/1.35 var(--display);letter-spacing:-.02em }
.rf-options label { position:relative;cursor:pointer }
.rf-options input { position:absolute;inset:0;opacity:0;margin:0;width:100%;height:100%;cursor:pointer }
.rf-options label span {
  display:flex;
  align-items:center;
  height:100%;
  min-height:44px;
  gap:10px;
  font-size:15px;
  font-weight:550;
  border-radius:6px;
}
.rf-options input:focus-visible+span { outline:3px solid var(--action);outline-offset:3px }
.rf-kits { display:grid;grid-template-columns:1fr 1fr;gap:8px }
.rf-kits label span { background:#fffefa;border:1px solid #cbc2b6;padding:6px 12px }
.rf-kits input:checked+span { background:#ffefdf;border-color:#dc9775 }
.rf-kits label:hover span { border-color:var(--action) }
.rf-kits svg rect { fill:#fffefa;stroke:#837669 }
.rf-kits svg path { stroke:none }
.rf-kits input:checked+span rect { fill:var(--action);stroke:var(--action) }
.rf-kits input:checked+span path { stroke:#fffefa;stroke-width:2 }
.rf-kits small { margin-left:auto;color:var(--quiet);font:500 11px var(--type) }
.rf-segments { display:flex;padding:4px;gap:4px;background:#eee7dd;border-radius:8px }
.rf-segments label { flex:1 }
.rf-segments label span { justify-content:center;text-align:center;min-height:36px;color:#49433b }
.rf-segments label:hover span { color:var(--action) }
.rf-segments input:checked+span { background:var(--ink);color:#fffaf2;box-shadow:0 2px 3px #281a0b1c }
.rf-summary {
  display:flex;
  flex-direction:column;
  justify-content:space-between;
  gap:21px;
  padding:clamp(22px,2.7cqi,34px);
  background:var(--ink);
  color:#fffaf2;
  border-radius:14px;
}
.rf-summary-title { display:flex;align-items:center;gap:8px;font:500 13px var(--type) }
.rf-summary-title svg { color:#ff8964 }
.rf-sizes { display:grid;grid-template-columns:1fr 1fr;gap:12px;margin:0 }
.rf-sizes dt { color:#e4ddd4;font-size:14px }
.rf-sizes dd { margin:1px 0 0;font:600 clamp(25px,3cqi,37px)/1.2 var(--display);letter-spacing:-.05em }
.rf-meter { display:flex;gap:3px;margin:14px 0;height:7px }
.rf-meter i { background:#ff7248;border-radius:2px }
.rf-meter i+i { background:#f6bd63 }
.rf-summary p { color:#e4ddd4;font-size:14px;line-height:1.45 }
.rf-handoff { border-top:1px solid #534d48;padding-top:19px }
.rf-handoff strong { font:650 19px/1.3 var(--display);letter-spacing:-.02em }
.rf-handoff p { margin-top:7px }
.rf-home .rf-continue { min-height:46px;background:#fff5e7;color:var(--ink);border-radius:6px;font-weight:620;gap:12px }
.rf-home .rf-continue:hover { background:#f6bd63 }
.rf-home .rf-continue:focus-visible { outline-color:#f6bd63 }
.rf-hero {
  display:grid;
  grid-template-columns:54% 46%;
  grid-template-areas:'pitch art' 'installer art';
  grid-template-rows:1fr auto;
  align-items:end;
  padding-block:clamp(36px,3.8cqi,48px) clamp(38px,3.7cqi,46px);
  min-height:clamp(440px,41.25cqi,512px);
}
.rf-pitch { grid-area:pitch;align-self:center;z-index:1 }
.rf-pitch h2 {
  font:700 clamp(38px,6.03cqi,77px)/.995 var(--display);
  letter-spacing:-.066em;
  color:var(--ink);
  text-wrap:initial;
}
.rf-pitch h2 span { color:var(--signal) }
.rf-pitch p {
  max-width:min(91%,45ch);
  color:#544e48;
  margin-top:clamp(16px,1.9cqi,24px);
  font-size:clamp(16px,1.57cqi,19px);
  line-height:1.5;
}
.rf-art {
  grid-area:art;
  justify-self:stretch;
  align-self:stretch;
  position:relative;
  margin-block:-1cqi !important;
  display:flex;
  align-items:center;
  justify-content:center;
}
.rf-paper {
  position:absolute;
  inset:-2% -2% 0;
  background-image:radial-gradient(#9d7c584b .8px,transparent 1px);
  background-size:14px 14px;
  mask-image:radial-gradient(ellipse at 50% 50%, #000 25%, transparent 76%);
}
.rf-art img {
  position:absolute;
  max-width:110%;
  width:auto;
  height:111%;
  object-fit:contain;
  transform:translate(1%,-3%);
  filter:drop-shadow(0 1.4cqi 1.25cqi #66320a24) drop-shadow(0 .28cqi .17cqi #66320a15);
}
.rf-art figcaption {
  position:absolute;
  bottom:.9cqi;
  left:50%;
  transform:translateX(-50%);
  color:var(--quiet);
  font:500 11px var(--type);
  white-space:nowrap;
}
.rf-installer { grid-area:installer;margin-top:clamp(18px,2.5cqi,32px);max-width:97%;position:relative }
.rf-tools { justify-content:space-between;margin-bottom:8px;gap:6px }
.rf-tools>span { font:500 11px var(--type);color:var(--quiet) }
.rf-shells { gap:24px }
.rf-shells button { position:relative;font-size:14px;font-weight:520;color:var(--quiet) }
.rf-shells button[aria-pressed=true] { color:var(--ink);font-weight:620 }
.rf-shells button[aria-pressed=true]:after { content:'';position:absolute;bottom:1px;height:3px;left:0;right:0;background:var(--signal) }
.rf-terminal {
  padding:7px 8px 7px 17px;
  gap:8px;
  border-radius:7px;
  background:var(--ink);
  color:#fff5e7;
  min-width:0;
  justify-content:space-between;
}
.rf-terminal code {
  display:block;
  min-width:0;
  font:500 clamp(11.5px,1.14cqi,14px)/1.5 var(--type);
  overflow-wrap:anywhere;
  white-space:pre-wrap;
  text-wrap:balance;
  user-select:all;
}
.rf-terminal code span { color:#ff8964 }
.rf-terminal .rf-copy { width:40px;height:40px;flex-shrink:0;border-radius:5px;color:#fff5e7;background:#383635 }
.rf-terminal .rf-copy:hover { background:#504b46;color:#fff }
.rf-terminal .rf-copy:focus-visible { outline:2px solid #f6bd63;outline-offset:2px }
.rf-hint { margin-top:11px;color:var(--quiet);font-size:13px;line-height:1.4 }
.rf-bottom { display:flex;align-items:center;gap:clamp(14px,2.7cqi,38px);padding-block:21px;border-top:1px solid var(--rule);color:var(--quiet);font-size:13px }
.rf-bottom div { align-items:center;gap:8px;color:#494640;line-height:1.3 }
.rf-bottom span { margin-left:auto;font:500 12px/1.4 var(--type) }

@container runfob-home (max-width:890px) {
  .rf-sheet { padding-inline:4.7cqi }
  .rf-plan { gap:3.2cqi;grid-template-columns:1fr 1fr }
  .rf-options label span { gap:7px;font-size:14px }
  .rf-kits small { display:none }
  .rf-hero { grid-template-columns:56% 44%;padding-block:36px 39px }
  .rf-pitch h2 { font-size:6.25cqi }
  .rf-pitch p { max-width:96% }
  .rf-installer { max-width:102%;width:102% }
  .rf-shells { gap:16px }
  .rf-terminal { padding-left:12px }
  .rf-terminal code { font-size:12px }
  .rf-bottom { gap:18px }
  .rf-bottom span { display:none }
}

@container runfob-home (max-width:690px) {
  .rf-sheet { padding-inline:6cqi }
  .rf-top { height:66px;gap:0 }
  .rf-nav { font-size:14px;gap:16px }
  .rf-lockup { font-size:22px;gap:5px }
  .rf-lockup img { width:29px;height:29px }
  .rf-nav .rf-try { padding:0 12px;gap:8px }
  .rf-plan { grid-template-columns:minmax(0,1fr);gap:17px;padding-block:20px }
  .rf-options fieldset { margin-top:13px }
  .rf-options p { margin-top:7px;font-size:14px }
  .rf-options legend { margin-bottom:6px;font-size:15px }
  .rf-summary { gap:12px;padding:17px;border-radius:10px }
  .rf-summary-title { font-size:12px }
  .rf-meter { margin:10px 0;height:5px }
  .rf-handoff { padding-top:12px }
  .rf-handoff strong { font-size:17px }
  .rf-handoff p { margin-top:4px }
  .rf-summary p,.rf-sizes dt { font-size:13px }
  .rf-kits small { display:inline }
  .rf-hero {
    grid-template-columns:minmax(0,1fr);
    grid-template-areas:'pitch' 'art' 'installer';
    grid-template-rows:auto;
    padding-block:30px 24px;
  }
  .rf-pitch h2 { font-size:min(10.65cqi,59px);letter-spacing:-.058em }
  .rf-pitch p { margin-top:15px;max-width:48ch;font-size:clamp(15px,3.8cqi,17px);line-height:1.42 }
  .rf-art { min-height:clamp(145px,44cqi,214px);margin:14px 0 0!important }
  .rf-art img { height:113%;max-width:98%;transform:translate(0,-2%) }
  .rf-art figcaption { display:none }
  .rf-installer { margin-top:9px;max-width:100%;width:100% }
  .rf-tools { margin-bottom:7px }
  .rf-shells { gap:18px }
  .rf-bottom { padding-block:15px;justify-content:space-between;gap:10px;font-size:12px }
  .rf-bottom div { gap:5px }
}

@container runfob-home (max-width:480px) {
  .rf-sheet { padding-inline:5.5cqi }
  .rf-lockup { font-size:21px }
  .rf-top { height:60px }
  .rf-top .rf-nav { font-size:13px;gap:12px }
  .rf-kits small { display:none }
  .rf-kits label span { padding:6px 8px }
  .rf-options label span { font-size:13px }
  .rf-options h2 { font-size:clamp(32px,10.6cqi,42px) }
  .rf-nav .rf-try { min-height:34px;padding:0 10px }
  .rf-nav .rf-try svg { display:none }
  .rf-access {position:static}
  .rf-note { top:calc(100% - 3px);max-width:100% }
  .rf-shells button { font-size:13px }
  .rf-shells { gap:15px }
  .rf-bottom div { flex-direction:column;text-align:center;flex:1;align-self:flex-start;gap:7px }
  .rf-hint { font-size:12px }
  .rf-tools>span {font-size:10px}
  .rf-terminal code { font-size:11.5px }
}

@container runfob-home (max-width:370px) {
  .rf-nav .rf-try {padding:0 8px}
  .rf-top .rf-nav {gap:9px}
  .rf-top .rf-nav button {gap:3px}
  .rf-lockup img {width:23px;height:23px}
  .rf-lockup {font-size:19px}
  .rf-shells {gap:12px}
  .rf-terminal .rf-copy {width:34px}
  .rf-terminal {gap:4px;padding-inline:9px 5px}
  .rf-tools>span {font-size:9px}
}

@container runfob-home (max-width:305px) {
  .rf-top .rf-nav {gap:7px}
  .rf-nav .rf-try {padding:0 6px}
  .rf-nav .rf-access svg {display:none}
  .rf-lockup {font-size:17px;gap:3px}
  .rf-summary {padding:16px}
  .rf-kits label span {padding:5px}
  .rf-options label span {font-size:12px;gap:5px}
}
</style>
