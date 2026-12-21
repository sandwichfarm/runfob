<script setup>
import { computed, ref, nextTick } from 'vue'
import { formatTime } from './runHistory.mjs'
import Icon from './ConsoleIcon.vue'
const props=defineProps({record:{type:Object,required:true},previous:Object,gamepad:Boolean})
const emit=defineEmits(['back','cue'])
const focus=ref(null)
const step=ref(-1)
const metric=ref(0)
const comparing=ref(false)
const bucket=ref(null)
const run=computed(()=>props.record)
const metrics=[
  {name:'CPU',label:'Average CPU',icon:'cpu',color:'var(--orange)',unit:'%',field:'cpu',max:200,value:v=>Math.round(v)+'%'},
  {name:'Memory',label:'Peak memory',icon:'ram',color:'var(--gold)',unit:'GiB',field:'peak',max:4,value:v=>v.toFixed(1)+' GiB'},
  {name:'Received',label:'Received',icon:'down',color:'var(--mint)',unit:'MiB',field:'download',value:v=>v.toFixed(0)+' MiB'},
  {name:'Sent',label:'Sent',icon:'up',color:'var(--cool)',unit:'MiB',field:'upload',value:v=>v.toFixed(0)+' MiB'}
]
const info=computed(()=>metrics[metric.value])
const outcome={passed:'Passed',failed:'Failed',canceled:'Canceled'}
const icons={passed:'check',failed:'close',canceled:'pause'}
const startIndex=(r,n)=>r.steps.slice(0,n).reduce((a,s)=>a+s.seconds,0)
const region=computed(()=>{
  if(step.value<0)return [0,run.value.seconds]
  const start=startIndex(run.value,step.value)
  return [start,start+run.value.steps[step.value].seconds]
})
const span=computed(()=>region.value[1]-region.value[0])
const scale=computed(()=>metric.value===0?'200%':metric.value===1?'4 GiB':max.value.toFixed(1)+' MiB/s')
const delta=computed(()=>props.previous?run.value.seconds-props.previous.seconds:0)
const label=computed(()=>step.value===-1?'Whole job':run.value.steps[step.value].name)
// Use the same sample trace for both the overview and the selected time window.
function sample(r){
  const base=r[info.value.field]
  const raw=Array.from({length:r.seconds},(_,i)=>{
    const pct=i/r.seconds
    const noise=(Math.cos((i+r.id)*.6)+Math.cos((i+2*r.id)*.2))*0.13
    switch(metric.value){
      case 0:return .85-.28*Math.cos(6.28*pct)+noise*.65
      case 1:return Math.min(.95,.18+pct*.96)+noise*.16
      case 2:return pct<.24?1.4+Math.cos(i)*.45:.08+Math.abs(noise)
      default:return pct>.88?1.9+Math.cos(i)*.45:.04+Math.abs(noise)*.5
    }
  })
  const total=raw.reduce((a,b)=>a+b,0)
  if(metric.value===0){
    const norm=raw.map(x=>Math.min(200,x*r.seconds*base/total))
    const deficit=base*r.seconds-norm.reduce((a,b)=>a+b,0)
    const room=norm.reduce((a,b)=>a+200-b,0)
    return norm.map(x=>x+deficit*(200-x)/room)
  }
  const divisor=metric.value===1?Math.max(...raw):total
  return raw.map(x=>x*base/divisor)
}
const selectedTrace=computed(()=>sample(run.value).slice(...region.value))
const otherTrace=computed(()=>{
  if(!props.previous||!comparing.value)return []
  const prev=props.previous
  const i=step.value<0?-1:prev.steps.findIndex(s=>s.name===label.value)
  if(i<0)return step.value<0?sample(prev):[]
  const start=startIndex(prev,i)
  return sample(prev).slice(start,start+prev.steps[i].seconds)
})
const max=computed(()=>info.value.max||Math.max(...selectedTrace.value,...otherTrace.value,.01)*1.12)
function series(data){
  const length=Math.min(data.length,90)
  return Array.from({length},(_,i)=>{
    const sample=data[Math.round(i*(data.length-1)/Math.max(1,length-1))]
    return [i*420/Math.max(1,length-1),113-104*sample/max.value]
  })
}
const points=computed(()=>series(selectedTrace.value))
const pointsOf=data=>data.map(v=>v.map(n=>n.toFixed(2)).join(',')).join(' ')
const path=computed(()=>pointsOf(points.value))
const readout=computed(()=>{
  const data=selectedTrace.value
  const sum=data.reduce((a,b)=>a+b,0)
  if(metric.value===1)return info.value.value(Math.max(...data))
  if(metric.value===0)return info.value.value(sum/data.length)
  return (sum>=10?Math.round(sum):sum.toFixed(1))+' MiB'
})
const marker=computed(()=>{
  if(bucket.value===null)return null
  const i=Math.round(bucket.value*(points.value.length-1))
  const value=selectedTrace.value[Math.round(bucket.value*(selectedTrace.value.length-1))]
  return {x:points.value[i][0],y:points.value[i][1],time:formatTime(region.value[0]+Math.round(bucket.value*span.value)),value:instant(value)}
})
function instant(value){
  return metric.value>=2?value.toFixed(2)+' MiB/s':info.value.value(value)
}
function choose(n){
  metric.value=n;bucket.value=null;emit('cue')
}
function highlight(n,refocus=false){
  step.value=n;bucket.value=null;emit('cue')
  if(refocus)nextTick(()=>focus.value?.querySelector('[data-step="'+n+'"]')?.focus({preventScroll:true}))
}
function compare(){
  if(!props.previous)return
  comparing.value=!comparing.value;emit('cue')
}
function hover(event){
  const rect=event.currentTarget.getBoundingClientRect()
  bucket.value=Math.max(0,Math.min(1,(event.clientX-rect.x)/rect.width))
}
function handleKey(key){
  if(key==='ArrowDown'||key==='ArrowUp'){
    const n=run.value.steps.length+1
    highlight((step.value+1+(key==='ArrowDown'?1:-1)+n)%n-1,true)
  }else if(key==='ArrowLeft'||key==='ArrowRight')choose((metric.value+(key==='ArrowRight'?1:-1)+metrics.length)%metrics.length)
  else if(key.toLowerCase()==='c')compare()
  else return false
  return true
}
defineExpose({handleKey})
</script>
<template>
  <div ref="focus" class="report" :class="run.result" :style="{'--plot':info.color}">
    <div class="backline">
      <button class="back" @click="emit('back')"><Icon name="left"/>Runs</button>
      <span>/</span><strong>#{{run.id}}</strong>
      <span class="stamp">{{run.earlier?'Last boot':'This boot'}} · {{run.start}}–{{run.stop}}</span>
      <button v-if="previous" class="compare" :aria-pressed="comparing" title="Compare with previous run (C)" @click="compare"><Icon name="switch" :size="16"/>{{comparing?'Hide comparison':'Compare with #'+previous.id}}</button>
    </div>
    <div class="headline">
      <div>
        <div class="title"><h2>{{run.job}}</h2><span class="badge"><Icon :name="icons[run.result]" :size="16"/>{{outcome[run.result]}}</span></div>
        <div class="metadata"><span>{{run.workflow}}</span><span><Icon name="branch" :size="14"/>{{run.ref}}</span><span>{{run.commit}}</span><span>Worker {{run.slot}}</span></div>
      </div>
      <div class="elapsed"><strong>{{formatTime(run.seconds)}}</strong>
        <small v-if="previous">{{delta===0?'Same duration':formatTime(Math.abs(delta))+(delta<0?' faster':' slower')}} than #{{previous.id}}</small>
        <small v-else>First recorded run</small>
      </div>
    </div>
    <div class="measures" role="group" aria-label="Select a resource chart">
      <button v-for="(m,i) in metrics" :key="m.field" :aria-pressed="metric===i" :style="{'--metric':m.color}" @click="choose(i)">
        <span><Icon :name="m.icon" :size="16"/>{{m.label}}</span>
        <strong>{{m.value(run[m.field])}}</strong>
        <small v-if="previous && comparing">vs {{m.value(previous[m.field])}}</small>
      </button>
    </div>
    <div class="deep">
      <div class="steps">
        <h3>Step timings</h3>
        <button data-initial-focus :aria-pressed="step===-1" data-step="-1" @click="highlight(-1)">
          <Icon name="clock" :size="16"/><span>Whole job</span><i/><b>{{formatTime(run.seconds)}}</b>
        </button>
        <button v-for="(s,i) in run.steps" :key="s.name" :data-step="i" :aria-pressed="step===i" @click="highlight(i)">
          <Icon :name="icons[s.result]" :size="16" :class="s.result"/><span>{{s.name}}</span>
          <i><em :style="{width:(s.seconds/run.seconds*100)+'%'}"/></i>
          <b>{{formatTime(s.seconds)}}</b>
        </button>
      </div>
      <div class="series">
        <div class="plot-title"><h3>{{info.name}}</h3><span>{{label}}</span></div>
        <div class="data">
          <span>{{marker?marker.time:metric===1?'Peak':metric===0?'Average':'Total'}}</span>
          <strong>{{marker?marker.value:readout}}</strong>
          <span v-if="comparing&&previous" class="legend">{{otherTrace.length?'#'+previous.id:'No matching step'}}</span>
        </div>
        <div class="plot" @pointermove="hover" @pointerdown="hover" @pointerleave="bucket=null">
          <span class="scale">{{scale}}</span>
          <svg viewBox="0 0 420 114" preserveAspectRatio="none" aria-hidden="true">
            <defs><linearGradient id="resource-area" x2="0" y2="1"><stop stop-color="var(--plot)" stop-opacity=".36"/><stop offset="1" stop-color="var(--plot)" stop-opacity=".03"/></linearGradient></defs>
            <polygon :points="'0,114 '+path+' 420,114'" fill="url(#resource-area)"/>
            <polyline v-if="otherTrace.length" :points="pointsOf(series(otherTrace))" stroke="#cbc8c0" stroke-dasharray="4 4"/>
            <polyline :points="path" stroke="var(--plot)"/>
            <g v-if="marker">
              <line :x1="marker.x" y1="0" :x2="marker.x" y2="114" stroke="#f8f6ef" stroke-width="1" stroke-dasharray="2 2"/>
              <circle :cx="marker.x" :cy="marker.y" r="3" fill="var(--plot)" stroke="#fff" stroke-width="1.5"/>
            </g>
          </svg>
        </div>
        <div class="axis"><span>{{formatTime(region[0])}}</span><span>{{formatTime(region[0]+span/2)}}</span><span>{{formatTime(region[1])}}</span></div>
      </div>
    </div>
    <div class="help"><span>↑↓ Steps &nbsp; ←→ Metrics &nbsp; <template v-if="previous">{{gamepad?'X':'C'}} Compare</template></span><span>{{comparing?'Chart times align by percentage of each interval.':'Select a step to zoom in.'}}</span></div>
  </div>
</template>
<style scoped>
.report {--result:var(--mint);--rule:#3b3b36}
.report.failed {--result:var(--failed)}
.report.canceled {--result:var(--gold)}
.report :is(h2,h3) {font:600 19px/1.2 var(--face);letter-spacing:-.03em}
.report button,.backline,.title,.headline,.badge,.metadata,.metadata span,.measures span,.data,.plot-title,.help,.axis {display:flex;align-items:center}
.report button {font:510 15px var(--font);gap:8px;min-height:36px;border:none;padding:0 10px;background:none;border-radius:5px;text-align:left;color:#e3e3dc}
.report button:hover {background:#ffffff09}
.report button:focus-visible {outline:2px solid #ff996e;outline-offset:-2px;z-index:1}
.backline,.headline,.deep,.help {padding-inline:var(--pad)}
.backline {padding-block:15px 3px;gap:14px;color:var(--subtle)}
.backline .back {color:var(--orange);padding-left:0}
.backline strong {font:500 15px var(--mono);color:#e4e3db}
.stamp {margin-left:auto;font:500 13px var(--mono);letter-spacing:0;text-transform:none;color:var(--subtle)}
.backline .compare {font-size:14px;border:1px solid #53534c}
.backline .compare[aria-pressed=true] {border-color:var(--orange);color:var(--orange)}
.headline {justify-content:space-between;gap:9px;padding-block:12px 21px}
.title {gap:16px}
.title h2 {font:620 clamp(23px,2.7cqw,33px)/1.2 var(--face);letter-spacing:-.04em}
.badge {font:540 15px var(--font);gap:6px;color:var(--result)}
.badge svg {padding:1px;border-radius:50%;border:1.5px solid currentColor;stroke-width:3}
.metadata {font:500 13px var(--mono);color:var(--subtle);gap:19px;margin-top:8px}
.metadata span {gap:6px}
.elapsed {text-align:right}
.elapsed strong {display:block;font:560 31px/1.2 var(--face);letter-spacing:-.025em}
.elapsed small {font-size:14px;color:var(--subtle)}
.measures {display:grid;grid-template-columns:repeat(4,1fr);background:#21211f;border-block:1px solid var(--rule)}
.measures button {display:block;border-radius:0;padding:16px var(--pad) 14px;position:relative}
.measures button+button {border-left:1px solid var(--rule)}
.measures button[aria-pressed=true] {background:#ffffff05;box-shadow:inset 0 -3px var(--metric)}
.measures span {gap:8px;font-size:14px;color:#cecec7}
.measures span svg {color:var(--metric)}
.measures strong {display:block;font:570 27px/1.3 var(--face);letter-spacing:-.02em;margin-top:4px;color:#f5f2ea}
.measures small {font-size:13px;font-weight:420;color:var(--subtle)}
.deep {display:grid;grid-template-columns:.94fr 1.06fr;gap:var(--pad);padding-block:14px;min-height:285px}
.steps h3 {margin-bottom:13px}
.steps button {display:grid;grid-template-columns:17px minmax(0,1fr) 25% 52px;width:100%;gap:12px;min-height:37px;font-size:15px}
.steps button[aria-pressed=true] {background:#382a22;color:#ff9a76;box-shadow:inset 3px 0 var(--orange)}
.steps b {font:500 14px var(--mono);text-align:right}
.steps i:not(:empty) {display:block;height:5px;background:#41413b;border-radius:2px}
.steps em {display:block;min-width:2px;height:100%;background:#c9c7bc;border-radius:2px}
.steps [aria-pressed=true] em {background:var(--orange)}
.steps svg.passed {color:var(--mint)}
.steps svg.failed {color:var(--failed)}
.steps svg.canceled {color:var(--gold)}
.series {padding-left:var(--pad);border-left:1px solid var(--rule);min-width:0}
.plot-title {gap:12px}
.plot-title span {font-size:15px;color:var(--subtle)}
.data {gap:10px;margin:17px 0;font:500 13px var(--mono);color:var(--subtle);min-height:30px}
.data strong {font:560 23px/1 var(--face);letter-spacing:-.02em;color:var(--plot)}
.legend {margin-left:auto;display:flex;gap:7px;align-items:center}
.legend::before {content:'';display:block;width:22px;border-top:2px dashed #cbc8c0}
.plot {cursor:crosshair;touch-action:pan-y;height:137px;background:repeating-linear-gradient(#ffffff12 0 1px,transparent 1px 27px);position:relative}
.scale {position:absolute;right:0;top:2px;color:var(--subtle);background:var(--bg);font:500 11px var(--mono);padding-left:6px;pointer-events:none}
.plot svg {fill:none;overflow:visible;width:100%;height:100%}
.plot polyline {stroke-width:2;stroke-linecap:round;stroke-linejoin:round;vector-effect:non-scaling-stroke}
.axis {justify-content:space-between;padding-top:8px;font:500 12px var(--mono);color:var(--subtle)}
.help {font-size:14px;color:var(--subtle);justify-content:space-between;padding-block:13px;border-top:1px solid var(--line);gap:16px}
@container(max-width:870px){
 .steps button {grid-template-columns:17px minmax(0,1fr) 16% 42px;gap:8px;font-size:14px;padding-inline:8px}
 .steps b {font-size:13px}
 .measures button {padding:15px 2.5cqw}
 .data {gap:7px}
 .data strong {font-size:20px}
 .help span:first-child {display:none}
}
@container(max-width:720px){
 .deep {grid-template-columns:minmax(0,1fr);gap:22px}
 .series {border-left:none;padding:0}
 .stamp {display:none}
 .backline .compare {margin-left:auto}
 .metadata {flex-wrap:wrap;gap:7px 14px;font-size:12px}
 .measures strong {font-size:23px}
 .measures span {font-size:13px;gap:4px}
 .elapsed {min-width:147px}
 .elapsed small {font-size:12px}
 .steps button {grid-template-columns:17px minmax(0,1fr) 27% 44px}
}
@container(max-width:540px){
 .measures {grid-template-columns:repeat(2,1fr)}
 .measures button:nth-child(3),.measures button:last-child {border-top:1px solid var(--rule)}
 .measures button {padding:12px var(--pad)}
 .title {flex-wrap:wrap;gap:6px 12px}
 .headline {display:block;padding-bottom:15px}
 .elapsed {display:flex;align-items:center;gap:12px;margin-top:10px;text-align:left}
 .elapsed strong {font-size:22px}
 .backline {gap:7px}
 .backline .compare {font-size:12px;padding:0 6px}
 .backline .back,.backline strong {font-size:14px}
 .steps button {grid-template-columns:17px minmax(0,1fr) 13% 41px}
 .metadata {font-size:11px}
 .data strong {font-size:18px}
 .data {font-size:12px;flex-wrap:wrap}
}
@container(max-width:360px){
 .compare svg {display:none}
 .metadata {gap:7px 10px}
 .measures span {font-size:12px}
 .steps button {grid-template-columns:17px minmax(0,1fr) 41px}
 .steps i {display:none!important}
 .backline .compare {font-size:11px}
}
</style>
