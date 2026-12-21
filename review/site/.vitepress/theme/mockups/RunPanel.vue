<script setup>
import { computed, nextTick, ref, watch } from 'vue'
import { EARLIER, summary, formatTime } from './runHistory.mjs'
import Icon from './ConsoleIcon.vue'
import RunReport from './RunReport.vue'

const props=defineProps({runs:{type:Array,required:true},slot:{type:String,default:''},gamepad:Boolean})
const emit=defineEmits(['back','cue'])
const surface=ref(null)
const chartMode=ref('seconds')
const report=ref(null)
const filter=ref('all')
const bySlot=ref(props.slot)
const period=ref('current')
const sort=ref('newest')
const selected=ref(0)
const inspecting=ref(null)
const limit=5
const periods=[['current','This boot'],['last','Last boot'],['both','Both boots']]
const outcomes=[['all','All'],['passed','Passed'],['failed','Failed'],['canceled','Canceled']]
const sorts=[['newest','Newest first'],['duration','Longest first'],['memory','Highest peak']]
const slots=[['','All workers'],['01','Worker 01'],['02','Worker 02'],['03','Worker 03']]
const all=computed(()=>[...props.runs,...EARLIER])
const inPeriod=computed(()=>period.value==='last'?EARLIER:period.value==='both'?all.value:props.runs)
const scoped=computed(()=>inPeriod.value.filter(r=>!bySlot.value||r.slot===bySlot.value))
const totals=computed(()=>summary(scoped.value))
const filtered=computed(()=>scoped.value.filter(r=>filter.value==='all'||r.result===filter.value))
const ordered=computed(()=>{
  const rows=filtered.value.slice()
  if(sort.value==='duration')rows.sort((a,b)=>b.seconds-a.seconds)
  if(sort.value==='memory')rows.sort((a,b)=>b.peak-a.peak)
  return rows
})
const page=computed(()=>Math.floor(selected.value/limit))
const offset=computed(()=>page.value*limit)
const shown=computed(()=>ordered.value.slice(offset.value,offset.value+limit))
const previous=computed(()=>all.value.find(r=>r.id<inspecting.value?.id&&r.job===inspecting.value.job&&r.ref===inspecting.value.ref))
const paged=computed(()=>ordered.value.length>limit)
const chart=computed(()=>[...scoped.value].reverse())
const maxValue=computed(()=>Math.max(...chart.value.map(r=>r[chartMode.value]),1))
const status={passed:'Passed',failed:'Failed',canceled:'Canceled'}
const icons={passed:'check',failed:'close',canceled:'pause'}
const display = r=>chartMode.value==='seconds'?formatTime(r.seconds):r.peak+' GiB'
const style = r=>({height:(100*r[chartMode.value]/maxValue.value)+'%'})
const count = code=>code==='all'?totals.value.total:totals.value[code]
function cycle(item,options,delta=1){
  const i=options.findIndex(([value])=>value===item.value)
  item.value=options[(i+options.length+delta)%options.length][0]
}
function changePeriod(){cycle(period,periods)}
function changeSort(){cycle(sort,sorts)}
function changeSlot(){cycle(bySlot,slots)}
function changeChart(){chartMode.value=chartMode.value==='seconds'?'peak':'seconds'}
watch([sort,filter,bySlot,period],()=>{selected.value=0;emit('cue')})
function focusSelected(){
  nextTick(()=>surface.value?.querySelector('[data-initial-focus]')?.focus({preventScroll:true}))
}
function select(i){
  if(!ordered.value.length)return
  selected.value=(i+ordered.value.length)%ordered.value.length
  focusSelected()
}
function inspect(row){
  const i=ordered.value.findIndex(r=>r.id===row.id)
  if(i>=0)selected.value=i
  inspecting.value=row
  emit('cue')
  focusSelected()
}
function back(){
  if(!inspecting.value){emit('back');return}
  inspecting.value=null
  focusSelected()
}
function openCurrent(){if(ordered.value.length)inspect(ordered.value[selected.value])}
function handleKey(key){
  if(key==='Escape')back()
  else if(inspecting.value)return report.value?.handleKey(key)??false
  else if(key==='ArrowDown'||key==='ArrowUp')select(selected.value+(key==='ArrowDown'?1:-1))
  else if(key==='ArrowLeft'||key==='ArrowRight'){
    cycle(filter,outcomes,key==='ArrowRight'?1:-1)
    nextTick(focusSelected)
  }else if(key==='PageUp'||key==='PageDown'){
    if(key==='PageDown'&&offset.value+limit<ordered.value.length)select(offset.value+limit)
    else if(key==='PageUp'&&page.value>0)select(offset.value-limit)
  }
  else if(key.toLowerCase()==='w'){changeSlot();nextTick(focusSelected)}
  else if(key.toLowerCase()==='t'){changePeriod();nextTick(focusSelected)}
  else if(key.toLowerCase()==='o'){changeSort();nextTick(focusSelected)}
  else if(key.toLowerCase()==='c')changeChart()
  else return false
  return true
}
defineExpose({handleKey,openCurrent})
</script>
<template>
  <div ref="surface" class="history">
    <RunReport v-if="inspecting" ref="report" :record="inspecting" :previous="previous" :gamepad="gamepad" @back="back" @cue="emit('cue')"/>
    <template v-else>
      <div class="history-head">
        <h2>Runs</h2>
        <span>{{period==='current'?'Since startup':period==='last'?'Saved on USB':'Current and saved jobs'}}</span>
        <button class="tool period" title="Change period (T)" @click="changePeriod"><Icon name="history" :size="16"/>{{periods.find(p=>p[0]===period)[1]}}<Icon name="switch" :size="14"/></button>
      </div>
      <div class="summary">
        <div class="stat"><span>Completed</span><strong>{{totals.total}}</strong><small>job runs</small></div>
        <div class="stat"><span>Pass rate</span><strong class="ok">{{totals.rate}}<em>%</em></strong><small>{{totals.passed}} of {{totals.total}}</small></div>
        <div class="stat"><span>Median time</span><strong>{{formatTime(totals.median)}}</strong><small>per job</small></div>
        <div class="stat total"><span>Worker time</span><strong>{{Math.floor(totals.seconds/60)}}<em>m</em> {{totals.seconds%60}}<em>s</em></strong><small>all slots</small></div>
        <div class="trend">
          <button @click="changeChart" title="Change chart (C)">{{chartMode==='seconds'?'Duration':'Peak memory'}} <Icon name="switch" :size="15"/><span>Oldest → newest</span></button>
          <div class="columns" role="group" :aria-label="chartMode==='seconds'?'Duration by job':'Peak memory by job'">
            <button v-for="r in chart" :key="r.id" @click="inspect(r)"
              :title="'#'+r.id+' · '+r.job+' · '+display(r)" :aria-label="'Inspect #'+r.id+' '+r.job+' '+display(r)+' '+r.result"
              :class="[r.result,{muted:filter!=='all'&&filter!==r.result,current:ordered[selected]?.id===r.id}]">
              <i :style="style(r)"/>
            </button>
          </div>
        </div>
      </div>
      <div class="filters">
        <div class="results" role="group" aria-label="Outcome">
          <button v-for="[code,title] in outcomes" :key="code" :class="code" :aria-pressed="filter===code" @click="filter=code">
            <i v-if="code!=='all'"/>{{title}} <b>{{count(code)}}</b>
          </button>
        </div>
        <button class="tool slot" title="Change worker (W)" @click="changeSlot">{{slots.find(p=>p[0]===bySlot)[1]}}<Icon name="switch" :size="14"/></button>
        <button class="tool order" title="Change order (O)" @click="changeSort">{{sorts.find(p=>p[0]===sort)[1]}}<Icon name="switch" :size="14"/></button>
      </div>
      <div class="line labels" aria-hidden="true">
        <span>Run</span><span>Job</span><span>Result</span><span>Slot</span><span>Duration</span><span>Avg CPU</span><span>Peak RAM</span><span>Finished</span><span/>
      </div>
      <div class="list">
        <button v-for="(row,i) in shown" :key="row.id" :class="['line','row',row.result,{active:selected===offset+i}]"
          :data-initial-focus="selected===offset+i?'':null" @focus="selected=offset+i" @click="inspect(row)">
          <span class="run-id">#{{row.id}}</span>
          <span class="job-info"><strong>{{row.job}}</strong><span>{{row.workflow}} · {{row.ref}}</span></span>
          <span class="result"><Icon :name="icons[row.result]" :size="15"/>{{status[row.result]}}</span>
          <span class="worker">{{row.slot}}</span>
          <span class="duration">{{formatTime(row.seconds)}}</span>
          <span class="cpu">{{row.cpu}}%</span>
          <span class="ram">{{row.peak.toFixed(1)}} GiB</span>
          <span class="time">{{row.earlier?'Prev. ':''}}{{row.stop.slice(0,5)}}</span>
          <Icon name="next" :size="16"/>
        </button>
        <div v-if="!shown.length" class="empty">
          <strong>No {{filter}} jobs for worker {{bySlot}}.</strong>
          <button class="tool" data-initial-focus @click="filter='all';nextTick(focusSelected)">Show all results</button>
        </div>
      </div>
      <div class="pagination">
        <span aria-live="polite">{{shown.length?(offset+1)+'–'+(offset+shown.length):0}} of {{ordered.length}} jobs</span>
        <span class="shortcuts">{{gamepad?'↑↓ Select    ←→ Filter    A Inspect':'↑↓ Select     ←→ Filter     Enter Inspect'}}</span>
        <button :disabled="!paged||!page" @click="select(offset-limit)"><Icon name="previous" :size="16"/>Previous</button>
        <button :disabled="offset+limit>=ordered.length" @click="select(offset+limit)">Next <Icon name="next" :size="16"/></button>
      </div>
    </template>
  </div>
</template>

<style scoped>
.history {--subtle:#b4b4ac;--cool:#93b5ff;--failed:#ff8b79;--status:var(--subtle);--font:'IBM Plex Sans Variable',sans-serif;min-height:541px;background:var(--bg);color:#f5f2ea}
.history :is(h2,h3,b,strong) {margin:0}
.history button {display:flex;align-items:center;gap:7px;min-height:34px;background:none;border:none;padding:0;cursor:pointer;border-radius:5px;color:inherit;line-height:1.3}
.history button:hover:not(:disabled) {background:#ffffff0b}
.history button:focus-visible {outline:2px solid #ff996e;outline-offset:-2px;z-index:1}
.history button:disabled {cursor:default;color:#73736d}
.history-head,.summary,.filters,.pagination {display:flex;align-items:center;padding:0 var(--pad)}
.history-head {gap:16px;padding-top:10px;padding-bottom:8px}
.history-head h2 {font:620 26px/1.2 var(--face);letter-spacing:-.03em}
.history-head>span {font-size:15px;color:var(--subtle)}
.history .tool {background:#242421;border:1px solid #484842;padding:0 10px;font-size:14px;font-weight:510;gap:10px}
.history .tool svg:last-child {color:var(--subtle)}
.history .period {margin-left:auto}
.summary {padding-block:14px;background:#21211f;border-block:1px solid var(--line);align-items:stretch}
.stat {display:flex;flex-direction:column;justify-content:space-between;padding-right:2.9cqw;min-width:14%}
.stat+.stat,.trend {padding-left:2.9cqw;border-left:1px solid #42423e}
.stat strong {font:560 clamp(26px,2.88cqw,35px)/1.14 var(--face);letter-spacing:-.04em;margin-block:4px}
.stat strong em {font-size:.64em;font-style:normal;letter-spacing:-.03em}
.stat span,.trend button {font:510 15px var(--font);color:#ddded6}
.stat small,.trend button span,.pagination {font-size:13px;font-weight:430;color:var(--subtle)}
.ok {color:var(--mint)}
.trend {flex:1;display:flex;flex-direction:column;gap:6px;min-width:0}
.trend>button {min-height:21px;width:100%;text-align:left}
.trend button span {margin-left:auto}
.trend button svg {color:var(--subtle)}
.columns {display:flex;gap:clamp(2px,.34cqw,5px);height:57px;background:repeating-linear-gradient(#ffffff10 0 1px,transparent 1px 14px)}
.columns button {height:100%;flex:1;border-radius:2px;align-items:flex-end;justify-content:center;min-width:0}
.columns button i {background:var(--status);width:100%;max-width:23px;border-radius:2px 2px 0 0;opacity:.85}
.columns button.muted {opacity:.35}
.columns button.current i {background:var(--orange);opacity:1}
.columns button:is(:hover,:focus-visible) i {box-shadow:0 0 0 1px #fff}
.filters {gap:10px;padding-block:13px 10px;flex-wrap:wrap}
.results {display:flex;align-items:center;gap:4px;margin-right:auto}
.history .results button {padding:0 10px;gap:7px;font-size:14px;font-weight:510;color:#c0c1ba}
.history .results [aria-pressed=true] {background:#3b3b37;color:#f5f2ea}
.results b {font:500 12px var(--mono);color:#bbbcb5}
.results i {width:6px;height:6px;border-radius:50%;background:var(--status)}
.passed {--status:var(--mint)}
.failed {--status:var(--failed)}
.canceled {--status:var(--gold)}
.history .line {width:100%;display:grid;grid-template-columns:8% minmax(0,1.9fr) 12% 6% 11% 10% 12% 9% 16px;align-items:center;gap:8px;padding:0 var(--pad)}
.line.labels {font:500 12px/1.5 var(--mono);color:var(--subtle);letter-spacing:.065em;text-transform:uppercase;padding-bottom:8px}
.history .row {border-top:1px solid #353531;border-radius:0;text-align:left;min-height:55px;font:500 14px var(--mono);color:#e4e3db}
.history .row.active {background:#30251f;box-shadow:inset 4px 0 #f35e31}
.active .run-id,.active>svg {color:var(--orange)}
.run-id,.row>svg,.worker,.time {color:#b4b5ad}
.job-info {min-width:0;display:flex;flex-direction:column;gap:3px;color:#b1b1a9;font-size:12px}
.job-info strong {font:540 16px/1.2 var(--font);color:#f7f5ef;letter-spacing:-.01em}
.job-info>* {white-space:nowrap;overflow:hidden;text-overflow:ellipsis}
.result {font:540 14px var(--font);display:flex;align-items:center;gap:7px;color:var(--status)}
.result svg {border:1.5px solid currentColor;border-radius:50%;padding:1px;stroke-width:3}
.empty {min-height:150px;display:flex;align-items:center;justify-content:center;gap:12px;flex-direction:column}
.list {min-height:275px}
.pagination {gap:15px;padding-block:7px;border-top:1px solid var(--line);color:#b9bab1;font-size:14px}
.pagination span:first-child {margin-right:auto}
.shortcuts {white-space:pre;margin-right:auto}
.pagination button {font-weight:550;min-height:32px}
@container(max-width:980px){
 .stat {padding-right:2.15cqw;min-width:14%}
 .stat+.stat,.trend {padding-left:2.15cqw}
 .trend button span {display:none}
 .history .line {grid-template-columns:8% minmax(0,1fr) 13% 6% 11% 10% 12% 16px}
 .labels span:nth-child(8),.time {display:none}
}
@container(max-width:770px){
 .history .line {grid-template-columns:10% minmax(0,1fr) 16% 7% 13% 14% 16px}
 .labels span:nth-child(6),.cpu,.total,.shortcuts {display:none}
 .history .row {font-size:13px}
 .filters {padding-block:12px;gap:7px}
 .results {width:100%}
 .results button {flex-grow:1;justify-content:center}
 .history .tool {font-size:13px}
 .history .slot,.history .order {flex:1;justify-content:space-between}
}
@container(max-width:610px){
 .summary {display:grid;grid-template-columns:repeat(3,1fr);padding-block:15px;row-gap:15px}
 .stat {padding-right:4px}
 .stat+.stat {padding-left:3cqw}
 .stat strong {font-size:clamp(21px,5.75cqw,26px)}
 .stat span,.trend button {font-size:13px}
 .stat small {font-size:12px}
 .trend {border:0;grid-column:span 3;padding:0}
 .trend button span {display:block}
 .columns {height:46px}
 .history-head {gap:7px;padding-block:13px}
 .history-head h2 {font-size:22px}
 .history-head>span {display:none}
 .history .results {gap:0}
 .history .results button {padding-inline:3px;gap:4px;font-size:13px}
 .results i {display:none}
 .history .labels {display:none}
 .history .row {grid-template-columns:47px minmax(0,1fr) max-content;grid-template-rows:auto auto;gap:5px;min-height:81px;padding-block:10px;font-size:12px}
 .row .run-id {grid-row:1}
 .row .job-info {grid-area:1/2/3/3}
 .row .result {grid-area:1/3;justify-self:end;font-size:13px;gap:5px}
 .row .worker {grid-area:2/1;font-size:11px}
 .worker::before {content:'W'}
 .row .duration {grid-area:2/3;justify-self:end}
 .row>svg,.ram {display:none}
 .job-info strong {font-size:15px;white-space:normal}
 .list {min-height:260px}
 .pagination {font-size:13px;gap:10px}
 .history .pagination button {gap:2px}
}
@container(max-width:345px){
 .history .results button,.history .tool {font-size:12px;padding-inline:3px;gap:3px}
 .results b {font-size:11px}
 .history .row {grid-template-columns:42px minmax(0,1fr) max-content}
 .row .result,.pagination,.stat span,.stat small {font-size:12px}
 .stat small {font-size:11px}
 .row .result svg {display:none}
}
</style>
