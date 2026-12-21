<script setup>
import { ref, computed, nextTick, onMounted, onUnmounted } from 'vue'
const views = [
  ['live','Workers','LiveMock','Open a worker for job details. Try pausing new work or adjusting the limit in Settings.'],
  ['runs','Runs','LiveMock','Pick a past run, inspect a step or resource chart, and compare the same job across runs.'],
  ['setup','Setup CLI','SetupMock','Select toolkits, change how they are delivered, then review the simulated USB write.'],
  ['boot','Boot & unlock','BootMock','Compare the three boot modes. A fixed example unlocks the profile.'],
  ['safe','Safe graphics','SafeMock','Use the same worker controls in a text console with a reduced color palette.'],
  ['site','Website','HomeMock','Try Plan USB. Pick the tools here and pass them to the simulated CLI for private setup and writing.'],
  ['docs','Documentation','DocsMock','Search the proposed guide and follow the first job from setup to the live panel.']
].map(([key,title,component,hint])=>({key,title,component,hint}))
const files=import.meta.glob('./mockups/*Mock.vue',{eager:true})
const current=ref('live')
const mode=ref('usb')
const plan=ref(null)
const viewProps=computed(()=>{
  if(['live','runs'].includes(current.value)) return {bootMode:mode.value,view:current.value}
  if(current.value==='setup')return {plan:plan.value}
  return {}
})
const revision=ref(0)
const screen=ref(null)
const view=computed(()=>views.find(v=>v.key===current.value))
const component=computed(()=>files['./mockups/'+view.value.component+'.vue']?.default)
const standalone=ref(false)
const indexOf = key => views.findIndex(v=>v.key===key)
function readLocation() {
  const key=location.hash.slice(1)
  if (indexOf(key)!==-1) current.value=key
  standalone.value=new URLSearchParams(location.search).has('screen')
  document.documentElement.classList.toggle('screen-only',standalone.value)
  if(standalone.value || location.hash) nextTick(focusPreview)
}
function focusPreview(){
  const target=screen.value?.querySelector('[data-initial-focus]')||screen.value?.querySelector('button:not(:disabled)')
  target?.focus({preventScroll:true})
}
function jump(key,nextMode) {
  if(indexOf(key)<0) return
  if (['usb','safe','ram'].includes(nextMode)) mode.value=nextMode
  if (key==='setup')plan.value=nextMode && Array.isArray(nextMode.tools)?nextMode:null
  current.value=key
  history.replaceState(history.state,'','#'+key)
  nextTick(()=>{
    if (screen.value.getBoundingClientRect().top<0) screen.value.scrollIntoView({block:'start'})
    focusPreview()
  })
}
function reset() {mode.value='usb';plan.value=null;revision.value++;nextTick(focusPreview)}
function restoreFocus() {
  requestAnimationFrame(()=>{
    if ((standalone.value||location.hash) && document.activeElement===document.body) focusPreview()
  })
}
onMounted(()=>{
  readLocation()
  window.addEventListener('hashchange',readLocation)
  if (document.readyState!=='complete') window.addEventListener('load',restoreFocus,{once:true})
  else restoreFocus()
})
onUnmounted(()=>{window.removeEventListener('load',restoreFocus);window.removeEventListener('hashchange',readLocation);document.documentElement.classList.remove('screen-only')})
</script>
<template>
  <div class="studio">
    <div v-if="!standalone" class="studio-head">
      <div><h1>runfob <span> / </span> Interface review</h1><p>Interactive mockups with sample data. No disks, secrets or GitHub accounts are accessed.</p></div>
      <button @click="reset"><span aria-hidden="true">↻</span> Reset preview</button>
    </div>
    <div v-if="!standalone" role="group" aria-label="Screen to preview" class="studio-tabs">
      <button v-for="(v,i) in views" :key="v.key" :aria-pressed="current===v.key" @click="jump(v.key)"><span>0{{i+1}}</span> {{v.title}}</button>
    </div>
    <div class="frame" ref="screen" :id="current" :data-view="current">
      <component v-if="component" :is="component" :key="view.component+revision" v-bind="viewProps"  @jump="jump"/>
      <div v-else class="building">{{view.title}} · In design</div>
    </div>
    <div v-if="!standalone" class="screen-note"><p>{{view.hint}}</p><div class="downloads"><a href="/interface-review.pdf" download>Save PDF</a><a :href="'/mockups.html?screen=1#'+current" target="_blank" rel="noopener">Open screen ↗</a></div></div>
  </div>
</template>
<style scoped>
.studio {padding:30px 0 0}
.studio-head,.studio-tabs,.screen-note {display:flex;align-items:center;justify-content:space-between;gap:14px}
.studio-head h1 {font-size:clamp(1.3rem,2vw,1.9rem);font-weight:560}
.studio-head h1 span {font-weight:400;color:#8a9c90;margin:0 6px}
.studio-head p,.screen-note {font-size:.875rem;line-height:1.55;color:var(--muted)}
.studio-head p {margin-top:5px}
.studio-head button {font-size:.85rem;display:flex;gap:7px;align-items:center;border:0;padding:7px 10px;border-radius:4px;white-space:nowrap;color:var(--muted)}
.studio-head button span {font-size:1.3em}
.studio-tabs {justify-content:flex-start;gap:5px;margin:20px auto 16px;flex-wrap:wrap}
.studio-tabs button {display:flex;align-items:center;gap:9px;padding:8px 14px;border:0;border-radius:5px;font-weight:510;font-size:.88rem}
.studio-tabs button span {font:500 .72rem var(--mono);color:var(--muted)}
.studio-tabs button[aria-pressed=true] {background:#164f3c;color:white}
.studio-tabs button[aria-pressed=true] span {color:#b7ecce}
.frame {width:100%;border-radius:11px;overflow:clip;box-shadow:0 10px 24px #172a2110,0 0 0 1px #14161725;isolation:isolate;position:relative;container-type:inline-size}
.screen-note {margin:19px 0 24px}
.screen-note a {white-space:nowrap}
.downloads {display:flex;gap:22px}
.building {padding:6em;text-align:center}
@media (max-width:760px) {
  .studio-head {align-items:flex-start}
  .studio-head h1 span {margin:0 2px}
  .studio-head button {padding:2px 0 2px 6px;white-space:normal;line-height:1.2}
  .studio-tabs {display:grid;grid-template-columns:repeat(4,minmax(0,1fr))}
  .studio-tabs button:last-child {grid-column:span 2}
  .studio-tabs button {padding:9px 5px;line-height:1.3;font-size:.79rem;justify-content:center;min-height:44px}
  .studio-tabs button span {display:none}
  .screen-note {flex-wrap:wrap}
}
@media(max-width:415px){
  .studio-tabs {grid-template-columns:repeat(3,minmax(0,1fr))}
  .studio-tabs button:last-child {grid-column:span 3}
}
:global(.screen-only .rail),:global(.screen-only .mast),:global(.screen-only #main > footer),:global(.screen-only .skip) {display:none!important}
:global(.screen-only .layout) {width:100%;padding:0}
:global(.screen-only .studio) {padding:0}
:global(.screen-only .frame) {border-radius:0;box-shadow:none}
</style>
