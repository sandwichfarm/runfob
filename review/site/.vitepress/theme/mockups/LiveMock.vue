<script setup>
import { ref, computed, watch, onMounted, onUnmounted, nextTick } from 'vue'
import Icon from './ConsoleIcon.vue'

import RunPanel from './RunPanel.vue'
import { RUNS, summary, formatTime, finishRun } from './runHistory.mjs'

const props = defineProps({bootMode:{type:String,default:'usb'},view:{type:String,default:'live'}})
const emit = defineEmits(['jump'])
const historyPanel = ref(null)
const runs = ref([...RUNS])
const stats = computed(()=>summary(runs.value))
const history = computed(()=>props.view==='runs')
const keepHistory = ref(false)
const historySlot = ref('')
function goTo(view,slot='') {
  panel.value=''
  historySlot.value=slot
  emit('jump',view)
  beep()
}
watch(history,(inHistory)=>{
  panel.value=''
  if(!inHistory)historySlot.value=''
})
const ram = computed(()=>props.bootMode==='ram')
const maximum = computed(()=>ram.value ? 2 : 3)
const roof = ref(maximum.value)
const now = ref(0)
const sound = ref(false)
const reduce = ref(false)
const paused = ref(false)
const selected = ref(0)
const panel = ref('')
const gamepad = ref(false)
const saved = ref(false)
const compact = ref(false)
const stopping = ref(false)
const details = {
  settings:'Settings',worker:'Worker',host:'System details',save:'Save defaults',power:'Drain and power off'
}
const surface = ref(null)
const drawer = ref(null)
const workerRef = ref([])
const openButton = ref(null)
const phase = ref('running')
let ticker, lastButtons=[], audio
const baseWorkers=[
  {id:'01', glyph:['010000010','001111100','011111110','110111011','111111111','001111100','010000010','110000011'], job:'Build Linux x64', workflow:'Release', ref:'main', commit:'0a4fe58', age:348, ram:'2.3',cpu:168, image:'Rust · native tools'},
  {id:'02', glyph:['001101100','001111100','011111110','101101101','111111111','011111110','010000010','001000100'], job:'Integration tests',workflow:'Checks',ref:'feat/cache',commit:'ef7210b',age:136,ram:'1.6',cpu:123,image:'Node.js · Python'},
  {id:'03', glyph:['000010000','001111100','011111110','010010010','011111110','000111000','001101100','011000110'], job:'Waiting for a job',workflow:'',ref:'',commit:'',age:0,ram:'0.2',cpu:0, image:'Rust · Node.js · Python'}
]
const baseline=[14,20,19,24,16,19,26,21,24,28,33,19,20,27,19,14,16,18,12,17,29,25,19,31,34,25,26,30,20,24,18,22,32,28,19,25,28,26,20,23,27,31,26,31,25,29,23,27,31,24,26,17,23,28,20,23,34,30,22,26]
const bandwidth=[3,5,4,8,7,10,7,4,10,9,13,20,4,5,3,7,6,9,7,27,18,14,3,4,12,7,24,5,11,15,12,31,33,6,8,9,7,22,17,16,10,4,6,21,15,20,12,8,9,12,10,26,17,20,18,12,13,8,14,19]
const tick = computed(()=>reduce.value?0:now.value)
const line = (values,step=0,ratio=1) => Array.from({length:42},(_,i)=> (i*4)+','+(39-ratio*values[(i+tick.value+step)%values.length]).toFixed(1)).join(' ')
const cpu = computed(()=> (phase.value==='running'?37:3)+(baseline[tick.value % baseline.length]-14)*.45)
const memory = computed(()=> ((ram.value?7.5:4.5)+(phase.value==='running'?3.9:.2)).toFixed(1))
const scratch = computed(()=>phase.value==='running'?1.7:0)
const slotStats = computed(()=>summary(runs.value.filter(row=>row.slot===current.value.id)))
const transfer = computed(()=>[ (18.2+bandwidth[tick.value%bandwidth.length]/2).toFixed(1), (3.4+baseline[tick.value%baseline.length]/10).toFixed(1)])
const workers = computed(()=>baseWorkers.slice(0,maximum.value).map((w,i)=>{
  const busy=i<2 && phase.value==='running'
  const stop=paused.value || i>=roof.value
  const idle=!busy&&!stop
  return {...w, busy, idle, name:busy?w.job:idle?'Waiting for a job':'Intake paused', state:busy?(stop?'Draining':'Running'):idle?'Idle':'Paused', load:busy?Math.min(200,w.cpu+baseline[(tick.value+13*i)%60]-baseline[13*i]):0, used:busy?w.ram:idle?'0.2':'0.0',time:busy?clock(w.age+now.value):'—'}
}))
const current=computed(()=>workers.value[selected.value]||workers.value[0])
const clock = seconds => [Math.floor(seconds/3600),Math.floor(seconds%3600/60),seconds%60].map(n=>String(n).padStart(2,'0')).join(':')
const busyCount=computed(()=>workers.value.filter(w=>w.busy).length)
const readyCount=computed(()=>workers.value.filter(w=>w.idle).length)
const pending=computed(()=>workers.value.filter(w=>w.busy&&w.state==='Draining').length)
const initialFocus=()=>surface.value.querySelector('[data-initial-focus]')
function beep(high=false) {
  if(!sound.value || !window.AudioContext) return
  try {
    audio ??= new window.AudioContext()
    const o=audio.createOscillator(), gain=audio.createGain(), t=audio.currentTime
    o.type='sine';o.frequency.setValueAtTime(high?740:540,t);o.frequency.exponentialRampToValueAtTime(high?940:640,t+.062)
    gain.gain.setValueAtTime(.0001,t);gain.gain.exponentialRampToValueAtTime(.045,t+.007)
    gain.gain.exponentialRampToValueAtTime(.0001,t+.09)
    o.connect(gain);gain.connect(audio.destination);o.start();o.stop(t+.096)
  } catch {sound.value=false}
}
function toggleSound(){sound.value=!sound.value;saved.value=false;beep(true)}
function togglePause(){
  if(stopping.value)stopping.value=false
  paused.value=!paused.value
  if(!paused.value)phase.value='running'
  beep()
}
function finish(){
  const id=runs.value[0].id
  for(const [i,w] of workers.value.entries())if(w.busy)runs.value.unshift(finishRun(w,id+1+i,now.value))
  phase.value='complete'
  if (stopping.value) close()
  beep(true)
}
function setCap(n){roof.value=Math.max(1,Math.min(maximum.value,n));saved.value=false;beep()}
function open(name,index) {
  if (index!==undefined) selected.value=index
  if(!panel.value) openButton.value=document.activeElement
  panel.value=name
  nextTick(()=>drawer.value?.querySelector('button')?.focus({preventScroll:true}))
  beep()
}
function close() {
  panel.value=''
  nextTick(()=>{ (openButton.value?.isConnected && surface.value?.contains(openButton.value) ? openButton.value : initialFocus())?.focus({preventScroll:true}) })
}
function showWorkers(i) {
  selected.value=(i+workers.value.length)%workers.value.length
  workerRef.value[selected.value]?.focus({preventScroll:true})
}
function movePanel(delta) {
  const buttons=[...drawer.value.querySelectorAll('button:not(:disabled)')]
  const active=buttons.indexOf(document.activeElement)
  buttons[(active+delta+buttons.length)%buttons.length]?.focus({preventScroll:true})
}
function handleKey(key) {
  if (key==='Escape' && panel.value) close()
  else if (key==='s'||key==='S') panel.value==='settings'?close():open('settings')
  else if (key==='m'||key==='M') toggleSound()
  else if (panel.value && ['ArrowDown','ArrowUp'].includes(key)) movePanel(key==='ArrowDown'?1:-1)
  else if (panel.value==='settings' && ['ArrowLeft','ArrowRight'].includes(key)) setCap(roof.value+(key==='ArrowRight'?1:-1))
  else if (!panel.value && ['r','R'].includes(key)) goTo(history.value?'live':'runs')
  else if (!panel.value && history.value) return historyPanel.value?.handleKey(key)??false
  else if (!panel.value && ['ArrowUp','ArrowDown'].includes(key)) showWorkers(selected.value+(key==='ArrowDown'?1:-1))
  else if (!panel.value && ['p','P'].includes(key)) togglePause()
  else return false
  return true
}
function onKey(e) {
  if(e.ctrlKey||e.metaKey||e.altKey||e.defaultPrevented) return
  if(e.repeat&&!e.key.startsWith('Arrow')) return
  if(handleKey(e.key)){e.preventDefault();return}
  if(e.key==='Tab'&&panel.value){
    const controls=[...drawer.value.querySelectorAll('button:not(:disabled)')]
    if(e.shiftKey && document.activeElement===controls[0]) {controls.at(-1)?.focus();e.preventDefault()}
    else if(!e.shiftKey&&document.activeElement===controls.at(-1)){controls[0]?.focus();e.preventDefault()}
  }
}
function keyFromPage(event){
  if(document.activeElement!==document.body||event.metaKey||event.ctrlKey||event.altKey)return
  if(!['r','s','p','m','ArrowDown','ArrowUp'].includes(event.key))return
  initialFocus()?.focus({preventScroll:true})
  onKey(event)
}
function pollController() {
  let pad
  try {pad=Array.from(navigator.getGamepads?.()||[]).find(p=>p?.connected)} catch {clearInterval(timer);return}
  if(!pad){gamepad.value=false;lastButtons=[];return}
  const actions={1:'Escape',2:'c',3:'r',4:'w',5:'t',8:'o',9:'s',12:'ArrowUp',13:'ArrowDown',14:'ArrowLeft',15:'ArrowRight'}
  const pressed=pad.buttons.map(b=>b.pressed)
  if(lastButtons.length && document.hasFocus()) pressed.forEach((v,i)=>{
    if(!v||lastButtons[i]) return
    gamepad.value=true
    if(i===0) {
      if(surface.value.contains(document.activeElement)) document.activeElement.click()
      else if(history.value)historyPanel.value?.openCurrent()
      else open('worker',selected.value)
    }else if(actions[i])handleKey(actions[i])
  })
  lastButtons=pressed
}
let timer
onMounted(()=>{
  reduce.value=window.matchMedia('(prefers-reduced-motion: reduce)').matches
  ticker=setInterval(()=>{if(!document.hidden)now.value++},1000)
  timer=setInterval(pollController,65)
  window.addEventListener('keydown',keyFromPage)
})
onUnmounted(()=>{window.removeEventListener('keydown',keyFromPage);clearInterval(ticker);clearInterval(timer);audio?.close()})
</script>

<template>
  <div ref="surface" class="console" :class="{compact,still:reduce}" @click.capture="$event.target.closest('button')?.focus({preventScroll:true})" @keydown="onKey">
    <div v-if="stopping && !busyCount" class="off">
      <img src="/brand/runfob.svg" alt="" width="58">
      <h2>Safe to power off</h2>
      <p>All workers stopped. Temporary workspaces cleared.</p>
      <button class="action" @click="stopping=false;togglePause()">Restart demo</button>
    </div>
    <div v-else :inert="!!panel">
      <div class="topline">
        <strong class="mark"><img src="/brand/runfob.svg" alt="">runfob</strong>
        <span class="target"><Icon name="branch" :size="17"/>orchard/api</span>
        <div class="view-tabs" role="group" aria-label="Dashboard">
          <button :aria-pressed="!history" @click="goTo('live')"><Icon name="slots" :size="17"/>Workers</button>
          <button :aria-pressed="history" @click="goTo('runs')" title="Runs (R)"><Icon name="history" :size="17"/>Runs <kbd>{{gamepad?'Y':'R'}}</kbd></button>
        </div>
        <span class="up"><i/>Online</span>
        <button class="audio" aria-label="Sound" title="Sound (M)" :aria-pressed="sound" @click="toggleSound">
          <Icon :name="sound?'audio':'muted'" :size="21"/>
        </button>
        <button class="options" title="Settings (S)" aria-keyshortcuts="s" @click="open('settings')"><Icon name="tune"/><span>Settings</span><kbd>S</kbd></button>
      </div>
      <RunPanel v-if="history" ref="historyPanel" :runs="runs" :slot="historySlot" :gamepad="gamepad" @back="goTo('live')" @cue="beep()"/>
      <template v-else>
      <div class="vitals">
        <button class="metric cpu" @click="open('host')">
          <span class="label"><Icon name="cpu"/>CPU load</span>
          <span class="number">{{Math.round(cpu)}}<small>%</small><span class="aside">8 cores</span></span>
          <svg class="graph" viewBox="0 0 164 40" preserveAspectRatio="none" aria-hidden="true">
            <defs><linearGradient id="cpu-shadow" x2="0" y2="1"><stop stop-color="#ff6c43" stop-opacity=".45"/><stop offset="1" stop-color="#ff6c43" stop-opacity=".02"/></linearGradient></defs>
            <polygon :points="'0,40 '+line(baseline)+' 164,40'" stroke="none" fill="url(#cpu-shadow)"/>
            <polyline :points="line(baseline)"/>
          </svg>
        </button>
        <button class="metric mem" @click="open('host')">
          <span class="label"><Icon name="ram"/>Memory</span>
          <span class="number">{{memory}}<small> / 16 GiB</small></span>
          <span class="memory-meter" aria-hidden="true"><i v-for="i in 40" :key="i" :class="{used:i<=Math.round(Number(memory)*2.5)}"/></span>
        </button>
        <button class="metric net" @click="open('host')">
          <span class="label"><Icon name="network"/>Network</span>
          <span class="number"><Icon name="down" :size="21"/>{{transfer[0]}}<Icon name="up" :size="21"/>{{transfer[1]}}<small> MB/s</small></span>
          <svg class="graph" viewBox="0 0 164 40" preserveAspectRatio="none" aria-hidden="true">
            <polyline :points="line(bandwidth)"/>
            <polyline :points="line(bandwidth,21,.46)" stroke="#99b8ff"/>
          </svg>
        </button>
        <button class="metric storage" @click="open('host')">
          <span class="label"><Icon name="folder"/>Workspaces</span>
          <span class="number">{{scratch.toFixed(1)}}<small> / {{maximum*2}} GiB</small></span>
          <span class="disk" aria-hidden="true"><i :style="{width:(100*scratch/(maximum*2))+'%'}"/></span>
          <span class="available">{{(maximum*2-scratch).toFixed(1)}} GiB free</span>
        </button>
      </div>
      <div class="workers">
        <div class="caption">
          <h2>Workers</h2>
          <span class="count">{{busyCount}} running<span v-if="pending"> · {{pending}} draining</span><span v-else> · {{readyCount}} idle</span></span>
          <button v-if="pending" class="demo" @click="finish()">Finish demo jobs</button>
          <button class="pause" :aria-pressed="paused" @click="togglePause"><Icon :name="paused?'play':'pause'" :size="15"/>{{paused?'Resume':'Pause intake'}}<kbd>P</kbd></button>
        </div>
        <div class="grid heads" aria-hidden="true">
          <span>Slot</span><span>Job</span><span>Status</span><span>CPU</span><span>Memory</span><span>Elapsed</span><span/>
        </div>
        <button v-for="(w,i) in workers" :key="w.id" class="grid job"
          :class="[{chosen:i===selected},w.state.toLowerCase()]" :ref="el=>workerRef[i]=el"
          :data-initial-focus="i===0?'':null" @focus="selected=i" @click="open('worker',i)">
          <span class="id">
            <svg viewBox="0 0 9 8" aria-hidden="true" fill="currentColor">
              <g v-for="(line,y) in w.glyph" :key="y">
                <template v-for="(v,x) in line" :key="x">
                  <rect v-if="v==='1'" :x="x" :y="y" width="1.02" height="1.02"/>
                </template>
              </g>
            </svg>{{w.id}}
          </span>
          <span class="job-info"><strong>{{w.name}}</strong><span v-if="w.busy">{{w.workflow}} <span> / </span> {{w.ref}}</span><span v-else>{{w.idle?'orchard/api':'No new jobs'}}</span></span>
          <span class="status"><i/>{{w.state}}</span>
          <span class="load"><span class="reader">CPU </span><span class="mini" aria-hidden="true"><i :style="{width:(w.load/2)+'%'}"/></span>{{w.load}}%</span>
          <span class="usage">{{w.used}} <span>GiB</span></span>
          <span class="elapsed">{{w.time}}</span>
          <Icon name="next"/>
        </button>
      </div>
      <button class="session" @click="goTo('runs')">
        <span class="since"><Icon name="clock" :size="16"/>Uptime <b>{{clock(8400+now)}}</b></span>
        <span><b>{{stats.total}}</b> runs</span>
        <span class="history-bars" aria-hidden="true">
          <i v-for="r in runs.slice(0,24).reverse()" :key="r.id" :class="r.result" :style="{height:Math.min(100,10+r.seconds/4.5)+'%'}"/>
        </span>
        <span><b class="good">{{stats.rate}}%</b> passed</span>
        <span><b class="bad">{{stats.failed}}</b> failed</span>
        <span class="median">Median <b>{{formatTime(stats.median)}}</b></span>
        <span class="more">View runs <Icon name="next" :size="16"/></span>
      </button>
      </template>
      <div class="bar">
        <button @click="open('host')"><Icon :name="ram?'ram':'plug'"/>{{ram?'RAM · USB safe to remove':'USB · Keep attached'}}</button>
        <button class="eth" @click="open('host')"><Icon name="eth"/>192.168.1.42</button>
        <span v-if="history" class="keys"><kbd>{{gamepad?'B':'Esc'}}</kbd> Back <kbd>{{gamepad?'Y':'R'}}</kbd> Workers</span>
        <span v-else-if="gamepad" class="keys"><kbd>↑↓</kbd> Select <kbd>A</kbd> Open <kbd>B</kbd> Back <kbd>Start</kbd> Settings</span>
        <span v-else class="keys"><kbd>↑↓</kbd> Select <kbd>Enter</kbd> Inspect <kbd>M</kbd> Sound</span>
        <button aria-label="Drain and power off" title="Drain and power off" @click="open('power')"><Icon name="power" :size="19"/></button>
      </div>
    </div>
    <div v-if="panel" class="shade" @click.self="close">
      <div class="drawer" ref="drawer" role="dialog" aria-modal="true" aria-labelledby="panel-title">
        <div class="panel-top">
          <h2 id="panel-title">{{details[panel]+(panel==='worker'?' '+current.id:'')}}</h2>
          <button @click="close" aria-label="Esc · Close"><kbd>Esc</kbd><Icon name="close"/></button>
        </div>
        <template v-if="panel==='settings'">
          <div class="setting cap"><div><strong>Worker limit</strong><small>Auto detected {{maximum}} slots</small></div>
            <div class="steps"><button v-for="n in maximum" :key="n" :aria-pressed="roof===n" @click="setCap(n)">{{n}}</button></div>
          </div>
          <p class="notice" role="status">{{pending?pending+(pending===1?' worker is draining.':' workers are draining.')+' Active jobs will finish.':paused?'Intake paused. Resume it from Workers.':'Changes apply now. Active jobs will finish.'}}</p>
          <button class="setting" role="switch" :aria-checked="sound" @click="toggleSound"><strong>Sound</strong><span class="switch"/></button>
          <button class="setting" role="switch" :aria-checked="compact" @click="compact=!compact;saved=false"><strong>Compact rows</strong><span class="switch"/></button>
          <button class="setting" role="switch" :aria-checked="reduce" @click="reduce=!reduce;saved=false"><strong>Reduce motion</strong><span class="switch"/></button>
          <button v-if="!ram" class="setting remember" role="switch" :aria-checked="keepHistory" @click="keepHistory=!keepHistory;saved=false">
            <span><strong>Keep run history on USB</strong><small>Encrypted summaries only. No job logs.</small></span>
            <span class="switch"/>
          </button>
          <button class="setting" @click="open('host')"><strong>System &amp; network</strong><Icon name="next"/></button>
          <div class="save">
            <small>{{ram?'Session only. The profile is detached.':saved?'Demo defaults saved.':'Session only until you save.'}}</small>
            <button v-if="!ram" class="action" @click="open('save')">Save defaults</button>
          </div>
        </template>
        <template v-else-if="panel==='host'">
          <h3>Host</h3>
          <dl>
            <dt>Booted from</dt><dd>{{ram?'RAM · USB detached':'USB · Keep attached'}}</dd>
            <dt>Processor</dt><dd>Ryzen 7 5700G</dd>
            <dt>CPU available</dt><dd>8 cores</dd>
            <dt>Memory free</dt><dd>{{(16-Number(memory)).toFixed(1)}} GiB</dd>
            <dt>Workspace free</dt><dd>{{(maximum*2-scratch).toFixed(1)}} GiB</dd>
            <dt>Uptime</dt><dd>{{clock(8400+now)}}</dd>
            <dt>Worker capacity</dt><dd>{{maximum}} · {{ram?'Memory':'CPU + RAM'}} limit</dd>
          </dl>
          <h3>Network</h3>
          <dl>
            <dt>Ethernet</dt><dd>1 Gbit/s</dd>
            <dt>IPv4</dt><dd>192.168.1.42</dd>
            <dt>Gateway</dt><dd>192.168.1.1</dd>
            <dt>GitHub API</dt><dd>Connected</dd>
          </dl>
          <button class="setting" @click="open('settings')"><strong>Settings</strong><Icon name="next"/></button>
        </template>
        <template v-else-if="panel==='worker'">
          <div class="focus-job"><span>{{current.state}}</span><h3>{{current.name}}</h3>orchard/api</div>
          <dl>
            <template v-if="current.busy">
              <dt>Workflow</dt><dd>{{current.workflow}}</dd>
              <dt>Branch</dt><dd>{{current.ref}}</dd>
              <dt>Commit</dt><dd>{{current.commit}}</dd>
              <dt>Elapsed</dt><dd>{{current.time}}</dd>
            </template>
            <dt>CPU · 2 cores</dt><dd>{{current.load}}%</dd>
            <dt>Memory</dt><dd>{{current.used}} GiB</dd>
            <template v-if="current.busy">
              <dt>Workspace</dt><dd>{{current.id==='01'?'1.1':'0.6'}} / 2 GiB</dd>
              <dt>Traffic</dt><dd>{{current.id==='01'?'191 ↓ 14':'68 ↓ 4'}} ↑ MiB</dd>
            </template>
            <dt>Toolkits</dt><dd>{{current.image}}</dd>
          </dl>
          <p class="notice">{{current.busy?'This workspace will be cleared when the job ends.':current.idle?'Registered and listening for one job.':'No new jobs will start here.'}}</p>
          <button class="setting" @click="goTo('runs',current.id)">
            <span><strong>Runs on worker {{current.id}}</strong><small>{{slotStats.total}} completed · {{slotStats.rate}}% passed · {{formatTime(slotStats.median)}} median</small></span><Icon name="next"/>
          </button>
          <button class="setting" @click="open('worker',(selected+1)%workers.length)"><strong>Next worker</strong><Icon name="next"/></button>
        </template>
        <template v-else-if="panel==='save'">
          <p class="body">On the live system, enter your boot passphrase to update the encrypted profile.</p>
          <p class="notice">This preview uses a sample profile. No data will be written.</p>
          <button class="action" @click="saved=true;open('settings')">Unlock demo profile and save</button>
        </template>
        <template v-else>
          <p class="body">Stop taking jobs and wait for {{busyCount}} active {{busyCount===1?'job':'jobs'}} to finish. Then clear the workspaces and shut down.</p>
          <button class="action" @click="stopping=true;paused=true;close()">Drain and power off</button>
          <button class="cancel" @click="close">Cancel</button>
        </template>
      </div>
    </div>
  </div>
</template>

<style scoped>
.console {
  --bg:#191918; --surface:#21211f; --line:#393935; --muted:#a9aaa2; --orange:#ff7950; --mint:#74d7ae;
  --gold:#f3be6d; --pad:clamp(16px,3cqw,39px); --face:'Space Grotesk Variable',sans-serif;
  --row:76px; --status:var(--mint);
  font: 16px/1.35 'IBM Plex Sans Variable',sans-serif; color:#f5f2ea; background:var(--bg);
  isolation:isolate; position:relative; font-variant-numeric:tabular-nums; color-scheme:dark;
}
.console :is(button,h2,h3,small,dl,kbd) {margin:0;letter-spacing:normal}
.console button {border:none;background:none;display:flex;align-items:center;gap:9px;padding:0;text-align:left;border-radius:6px;min-height:38px;line-height:1.28}
.console button:hover {background:#ffffff0b}
.console :focus-visible {outline:2px solid #ff996e;outline-offset:-2px;z-index:1}
.console :is(svg,img){flex:none}
.console kbd {display:inline-flex;align-items:center;justify-content:center;min-width:21px;padding:2px 5px 3px;border:1px solid #565650;border-radius:4px;font:500 12px/1.12 var(--mono);color:#c3c4bb}
.console :is(h2,h3) {font:620 26px/1.15 var(--face);letter-spacing:-.032em}
.topline,.mark,.target,.up,.bar,.keys,.caption,.label,.number,.status,.id,.load,.panel-top,.save {display:flex;align-items:center}
.topline {padding:0 var(--pad);height:78px;gap:14px;background:#1e1e1c;border-bottom:1px solid var(--line)}
.mark {gap:8px;font:700 29px/1 var(--face);letter-spacing:-.052em}
.mark img {width:39px}
.target {margin-left:7px;gap:9px;padding-left:22px;border-left:1px solid #43433e;font:500 15px/1.6 var(--mono);color:#cecec5}
.target svg {color:var(--muted)}
.up {gap:9px;font-weight:510;margin-left:auto;margin-right:12px;color:var(--mint)}
.up i,.status i {width:8px;height:8px;border-radius:50%;background:currentColor}
.up i {box-shadow:0 0 0 4px #75d7ae16}
.console .audio {width:40px;height:40px;justify-content:center;color:#dddcd3}
.audio[aria-pressed=true] {color:var(--gold)}
.console :is(.options,.pause,.demo) {font-size:15px;font-weight:510;padding:0 12px;border:1px solid #4b4b46}
.console .options {background:#2b2b28;height:40px}
.console :is(.options,.pause,.demo):hover {background:#3a3a35}
.vitals {display:grid;grid-template-columns:repeat(3,minmax(0,1fr));border-bottom:1px solid var(--line);background:#21211f}
.console .metric {align-items:stretch;flex-direction:column;justify-content:flex-start;border-radius:0;padding:24px var(--pad) 25px;gap:5px;min-width:0}
.metric+.metric {border-left:1px solid var(--line)}
.label {gap:9px;font-weight:510;font-size:15px;color:#cecec7}
.label svg {color:var(--color)}
.number {gap:1px;line-height:1.2;font-family:var(--face);font-weight:560;font-size:clamp(24px,3cqw,36px);letter-spacing:-.035em;white-space:nowrap;margin-bottom:8px}
.number small {font-size:.64em;font-weight:450;color:#c4c4bd;letter-spacing:-.03em;align-self:baseline;margin-left:4px}
.number .aside {margin-left:auto;color:var(--muted);font:500 13px var(--mono);letter-spacing:0}
.cpu {--color:var(--orange)}
.mem {--color:var(--gold)}
.net {--color:var(--mint)}
.net .number {font-size:clamp(24px,2.7cqw,33px);line-height:1.3}
.number svg {margin:0 3px 0 -3px;color:var(--color)}
.number svg+svg {color:#99b8ff;margin-left:14px}
.net small {margin-left:8px;font-size:.57em}
.graph {width:100%;height:40px;overflow:visible;stroke:var(--color);fill:none;background:repeating-linear-gradient(#ffffff0e 0 1px,transparent 1px 13px);margin-top:auto}
.graph polyline {stroke-width:2;stroke-linecap:round;stroke-linejoin:round;vector-effect:non-scaling-stroke}
.memory-meter {display:grid;grid-template-columns:repeat(40,1fr);gap:clamp(1px,.23cqw,3px);height:32px;margin:auto 0 4px}
.memory-meter i {background:#454540;border-radius:1px}
.memory-meter .used {background:var(--color)}
.caption {gap:15px;margin:0 var(--pad);padding:26px 0 20px}
.count {color:#babab3;font-size:15px;margin-right:auto}
.console .pause {padding:0 11px;font-size:14px}
.console .demo {color:var(--gold);font-size:14px}
.console .grid {display:grid;grid-template-columns:10% minmax(0,1fr) 15% 15% 13% 11% 18px;align-items:center;gap:8px;padding:0 var(--pad)}
.heads {font:500 12px/1.5 var(--mono);color:var(--muted);letter-spacing:.065em;text-transform:uppercase;padding-bottom:11px!important}
.console .job {width:100%;min-height:var(--row);border-radius:0;border-top:1px solid #343430;font:500 15px var(--mono);color:#e2e1da}
.console .compact,.console.compact {--row:69px}
.console .chosen {background:linear-gradient(90deg,#36271f 0%,#2b221e 100%);box-shadow:inset 4px 0 #f35e31;border-top-color:#503327}
.console .chosen:hover {background:#382c25}
.console .chosen+.job {border-top-color:#503327}
.id {gap:clamp(10px,1.35cqw,17px)}
.id svg {color:var(--orange);width:32px;shape-rendering:crispEdges}
.job:nth-child(4) .id svg {color:var(--gold)}
.job:is(.idle,.paused) .id svg {color:#abaea5}
.job-info {display:flex;flex-direction:column;gap:5px;min-width:0}
.job-info strong {font:560 18px/1.25 'IBM Plex Sans Variable',sans-serif;letter-spacing:-.015em;color:#faf8f2}
.job-info>span {font-size:13px;color:#aeafa8}
.job-info>span>span {color:#919188}
.job-info>* {white-space:nowrap;text-overflow:ellipsis;overflow:hidden}
.status {font:540 15px 'IBM Plex Sans Variable',sans-serif;gap:9px;color:var(--status)}
.idle,.paused {--status:#b1b2aa}
.idle .status i {background:transparent;outline:1.5px solid currentColor;outline-offset:-1px}
.draining {--status:var(--gold)}
.reader {clip-path:inset(50%);width:1px;height:1px;position:absolute;overflow:hidden}
.load {gap:10px}
.mini {width:min(5.2cqw,62px);height:6px;background:#494941;display:block;border-radius:2px}
.mini i {display:block;background:var(--orange);height:100%;border-radius:2px}
.usage span,.job>svg,.job:is(.idle,.paused) :is(.elapsed,.job-info strong,.usage,.load){color:#adaea6}
.chosen>svg {color:var(--orange)}
.bar {background:#21211f;border-top:1px solid var(--line);padding:9px var(--pad);gap:24px;color:#b8b8b0;font-size:14px}
.bar button:first-child {color:#e5e3db}
.bar button:first-child svg {color:var(--gold)}
.bar button:last-child {width:36px;justify-content:center}
.bar button:hover {color:#fff}
.bar .eth {font:500 13px var(--mono)}
.keys {gap:7px;margin-left:auto;font-size:13px}
.keys kbd:not(:first-child) {margin-left:11px}
.shade,.off {display:flex}
.off {min-height:630px;align-items:center;gap:18px;justify-content:center;flex-direction:column;text-align:center;padding:30px}
.shade {position:absolute;inset:0;z-index:3;justify-content:flex-end;background:#0e0e0d9c}
.drawer {background:#232320;width:min(438px,100%);border-left:1px solid #4b4b45;padding:28px;max-height:100%;overflow:auto;box-shadow:-14px 0 48px #0002}
.drawer::-webkit-scrollbar {width:8px}
.drawer::-webkit-scrollbar-thumb {background:#75756d}
.panel-top {justify-content:space-between;margin-bottom:22px}
.panel-top button {padding:0 6px}
.setting,.console button.setting,.save {display:flex;justify-content:space-between;align-items:center;width:100%;min-height:61px;border-top:1px solid #42423d;border-radius:0;gap:12px}
.setting strong {font-weight:520}
.setting small,.save small {display:block;font-size:14px;color:#b9bab1}
.cap {padding:16px 0 12px}
.steps {display:flex;gap:6px}
.console .steps button {width:40px;justify-content:center;border:1px solid #6f6f65}
.console .steps [aria-pressed=true],.console .action {background:var(--orange);color:#211d19;border-color:transparent;font-weight:620}
.console .action,.console .cancel {font-size:15px;padding:9px 14px;justify-content:center}
.console .action:hover {background:#ff9978}
.switch {width:42px;height:24px;border-radius:20px;position:relative;background:#65665f}
.switch::before {content:'';position:absolute;inset:4px auto 4px 4px;background:white;width:16px;border-radius:100%}
[aria-checked=true] .switch {background:var(--orange)}
[aria-checked=true] .switch::before {left:auto;right:4px;background:#292622}
.save {margin-top:10px;padding-top:20px}
.save small {max-width:22ch}
.notice {font-size:15px;padding:13px 15px;background:#393228;color:#f6cb8b;border-left:2px solid var(--gold);margin:7px 0 18px;line-height:1.5}
.drawer h3,.focus-job>span {font:500 13px var(--mono);letter-spacing:.08em;text-transform:uppercase;color:var(--mint)}
.drawer dl {display:grid;grid-template-columns:max-content auto;gap:14px 12px;margin:18px 0 28px}
.drawer dt {color:#b9bab1}
.drawer dd {margin:0;text-align:right;font:500 14px/1.5 var(--mono)}
.focus-job {margin-bottom:26px;color:#b9bab1}
.focus-job h3 {font:610 26px/1.25 var(--face);margin:6px 0;text-transform:none;color:#f5f2ea;letter-spacing:-.025em}
.body {margin:20px 0 26px;line-height:1.55}
.cancel {margin-top:12px!important;border:1px solid #64645d!important}
@container(max-width:930px){
 .console .grid {grid-template-columns:10% minmax(0,1fr) 15% 11% 14% 12% 18px}
 .mini,.aside {display:none}
 .id {gap:8px}
 .id svg {width:25px}
 .net .number svg {width:16px}
 .net .number svg+svg {margin-left:7px}
 .bar {gap:14px}
 .console .job {font-size:14px}
}
@container(max-width:740px){
 .console {--row:77px}
 .topline {height:64px;gap:9px}
 .mark {font-size:24px;gap:6px}
 .mark img {width:33px}
 .target {margin-left:3px;padding-left:11px;font-size:13px}
 .topline .up {font-size:14px;margin-right:3px}
 .console .options {padding:0 8px}
 .options kbd,.target svg,.keys,.pause kbd,.heads>span:nth-child(4),.console .load {display:none}
 .console .metric {padding:18px 14px}
 .label {font-size:14px;gap:6px}
 .number {font-size:23px}
 .net .number {font-size:20px}
 .console .grid {grid-template-columns:10% minmax(0,1fr) 17% 15% 14% 16px;gap:6px}
 .id {flex-direction:column;gap:3px;align-items:flex-start;font-size:12px}
 .id svg {width:22px}
 .job-info strong {font-size:16px}
 .bar button:last-child {margin-left:auto}
 .bar {font-size:13px}
 .caption {flex-wrap:wrap;gap:10px}
 .caption h2 {font-size:22px}
 .caption .count {font-size:14px}
}
@container(max-width:585px){
 .options span {clip-path:inset(50%);width:1px;height:1px;position:absolute;overflow:hidden}
 .topline .target,.console .heads,.bar .eth {display:none}
 .console .options {border:none;padding:0 6px;background:transparent}
 .vitals {grid-template-columns:1fr 1fr}
 .vitals .net {grid-column:span 2;border-top:1px solid var(--line);border-left:none;position:relative}
 .console .metric {padding:14px var(--pad)}
 .number {margin:0 0 6px;font-size:24px}
 .graph {height:25px}
 .memory-meter {height:22px;margin-bottom:2px}
 .net .graph {position:absolute;right:var(--pad);top:22px;width:calc(100% - 235px);height:36px}
 .net .number {margin:0;font-size:21px}
 .caption {padding:17px 0 13px;gap:5px;display:grid;grid-template-columns:auto max-content}
 .caption .count {grid-column:1;font-size:13px}
 .console .pause {grid-column:2;grid-row:1/3;min-height:38px;font-size:13px;padding:0 8px;gap:5px}
 .console .demo {grid-column:1/3;justify-content:center;font-size:13px}
 .console .job {min-height:97px;grid-template-columns:32px minmax(0,1fr) max-content 13px;grid-template-rows:auto auto;gap:7px;position:relative;padding-block:13px;font-size:12px}
 .compact .job {min-height:79px;padding-block:7px}
 .id {grid-row:1/3;align-items:center;gap:6px}
 .job-info {gap:3px}
 .job-info strong {font-size:15px;white-space:normal}
 .job-info>span {font-size:12px}
 .status {font-size:13px;gap:5px;justify-self:end}
 .status i {width:6px;height:6px}
 .job>svg {grid-row:1/3;grid-column:4;width:15px}
 .console .usage {grid-column:2}
 .elapsed {justify-self:end}
 .drawer {padding:19px;border-left:none}
 .drawer dl {gap:13px 4px;font-size:14px}
 .drawer dd {font-size:13px}
 .console .steps button {width:32px}
 .drawer h2 {font-size:22px}
 .drawer .setting strong {font-size:15px}
 .console .action {font-size:14px}
 .save small,.setting small {font-size:13px}
}
@container(max-width:345px){
 .console {--pad:11px}
 .topline {gap:3px}
 .mark img {width:27px}
 .mark {font-size:21px}
 .up {margin-right:0}
 .number {font-size:21px}
 .net .number {font-size:18px}
 .net .graph {width:calc(100% - 195px)}
 .console .job {grid-template-columns:25px minmax(0,1fr) max-content 10px}
 .console .pause svg {display:none}
 .drawer {padding:15px}
 .drawer dd {overflow-wrap:anywhere}
}

.view-tabs {display:flex;align-items:stretch;gap:7px;align-self:stretch;margin-left:auto}
.console .view-tabs button {font-size:15px;position:relative;font-weight:510;color:#b8b9b1;border-radius:0;padding:0 12px}
.console .view-tabs [aria-pressed=true] {color:#f7f5ed;box-shadow:inset 0 -3px #f66539}
.view-tabs [aria-pressed=true] svg {color:var(--orange)}
.vitals {grid-template-columns:1fr .99fr 1.16fr .93fr}
.console .metric {padding:20px min(2.45cqw,31px);gap:4px}
.storage {--color:#a7b7f9}
.storage .disk {height:8px;display:block;margin:auto 0 0;background:#454540;border-radius:2px;overflow:hidden}
.storage .disk i {height:100%;display:block;background:var(--color)}
.storage .available {font:500 13px/1.5 var(--mono);color:#bfbdba;margin:4px 0 1px}
.console .session {min-height:60px;width:100%;display:flex;gap:clamp(12px,2.4cqw,32px);border-top:1px solid #373733;padding:0 var(--pad);border-radius:0;color:#babab3;font-size:15px}
.session span {display:flex;gap:6px;align-items:center}
.session .since {padding-right:min(2.38cqw,29px);border-right:1px solid #42423d}
.session b {font:500 15px var(--mono);color:#e6e5df}
.session .good {color:var(--mint)}
.session .bad {color:#ff9482}
.session .more {margin-left:auto;color:var(--orange);font-weight:550}
.session .history-bars {align-items:end;gap:3px;height:26px;flex:1;max-width:173px}
.history-bars i {flex:1;background:var(--mint);border-radius:1px}
.history-bars .failed {background:#f28370}
.history-bars .canceled {background:var(--gold)}
.caption {padding-block:20px 16px}
.drawer {padding-block:24px}
.drawer dl {gap:11px 10px;margin:17px 0 20px}
.setting,.console button.setting {min-height:57px}
.drawer .remember {min-height:70px}
.drawer .setting .switch {flex-shrink:0}
.panel-top {margin-bottom:13px}
@container(max-width:1010px){
  .topline {gap:9px}
  .target {margin-left:2px;padding-left:14px;font-size:14px}
  .console .view-tabs button {padding:0 8px;gap:6px}
  .view-tabs kbd,.target svg,.session .history-bars,.metric .aside {display:none}
  .number {font-size:clamp(23px,3.2cqw,32px)}
  .net .number {font-size:clamp(20px,2.87cqw,30px)}
  .number svg+svg {margin-left:7px}
  .caption {padding-block:19px 15px}
  .console .session {gap:2.1cqw;font-size:14px}
  .session b {font-size:14px}
}
@container(max-width:820px){
  .target,.session .since svg,.options kbd {display:none}
  .console .metric {padding:15px 2.15cqw}
  .label {font-size:14px}
  .number {font-size:22px}
  .net .number {font-size:19px}
  .net .number svg {width:14px;margin-right:2px}
  .net small {margin-left:4px}
  .storage .available {font-size:12px}
  .console .session {gap:2.3cqw;font-size:13px}
  .session b {font-size:13px}
  .session .since {padding-right:0;border:none}
}
@container(max-width:700px){
  .vitals {grid-template-columns:repeat(2,minmax(0,1fr))}
  .vitals .net,.vitals .storage {grid-column:span 1;border-top:1px solid var(--line);position:static}
  .vitals .net {border-left:0}
  .vitals .net .graph {position:static;width:100%;height:28px}
  .console .metric {padding:13px var(--pad)}
  .number {margin:0 0 5px}
  .storage .disk {margin-bottom:0}
  .storage .available {margin:0}
  .memory-meter {height:24px;margin:auto 0}
  .graph {height:28px}
  .console .view-tabs button {font-size:14px;padding:0 6px}
  .console .session {display:grid;grid-template-columns:repeat(3,auto);gap:9px 13px;padding-block:12px;justify-content:space-between}
  .session .since {grid-row:2;grid-column:1/3}
  .session .more {grid-row:2;grid-column:3;gap:2px}
  .session .median {display:none}
  .session span {gap:4px}
}
@container(max-width:610px){
  .topline {height:auto;flex-wrap:wrap;gap:0 6px;padding-top:10px}
  .view-tabs {order:4;flex-basis:100%;margin:6px 0 0;gap:7px}
  .console .view-tabs button {flex-grow:1;justify-content:center;min-height:41px}
  .net .number {font-size:clamp(17px,4.2cqw,20px)}
  .vitals .net .graph {margin-top:5px}
  .console .net .number svg {width:12px;margin:0 0 0 -2px}
  .console .net .number svg+svg {margin-left:5px}
  .console .net small {font-size:10px}
}
@container(max-width:400px){
  .console .metric {padding:12px}
  .net .number {font-size:16px}
  .console .session {gap:9px 6px;font-size:12px}
  .session b {font-size:12px}
  .number {font-size:20px}
  .storage .available {font-size:11px}
}
@container(max-width:340px){
  .label {font-size:13px;gap:4px}
  .label svg {width:15px}
  .console .metric {padding:10px 8px}
  .number {font-size:19px}
  .net .number {font-size:14px}
  .console .net small {margin-left:1px;font-size:9px}
}
</style>
