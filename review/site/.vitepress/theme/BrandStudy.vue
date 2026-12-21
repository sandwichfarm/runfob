<script setup>
import { ref, computed } from 'vue'

const choices = [
  {title:'Bootjay',id:'bootjay',spoken:'BOOT-jay',detail:'A jay with two USB contacts in its wing.',desc:'“Boot” tells you how it starts. The bird gives the drive a recognizable silhouette, even on a small boot screen. The folded wing doubles as a USB plug.',caveat:'Someone hearing the name may type “Boot J”. Keep the full spelling next to the first spoken mention.',colors:['#101E42','#265AF4','#9AD4FF','#F4F7FF'],type:'Manrope',line:'Boot a spare PC. Put it to work.'},
  {title:'runfob',id:'runfob',spoken:'RUN-fob',detail:'A keyring tag with a terminal prompt.',desc:'The shortest, most literal option. A key fob sits next to the things you carry every day. The cutout connects that familiar object to the command line.',caveat:'It can sound like Runpod, an existing cloud platform. A fob may also suggest a security key.',colors:['#211F1E','#EF4C24','#F6BD63','#FFF5E7'],type:'Space Grotesk',line:'Carry a runner on your keyring.'},
  {title:'Jithop',id:'jithop',spoken:'JIT-hop',detail:'A leaping rabbit with USB ears.',desc:'JIT refers to the just-in-time worker that takes a single job. “Hop” suggests moving the drive to the next PC. The two upright ears borrow their shape from a USB plug.',caveat:'Developers may think of a just-in-time compiler. Keep the name intact because Jit already identifies a security product.',colors:['#35186B','#8252EC','#CBF26D','#F4EFFF'],type:'Outfit',line:'One job. One fresh runner.'}
]
const selected = ref(1)
const mode = ref('Color')
const item = computed(()=>choices[selected.value])
const suffix = computed(() => mode.value === 'Color' ? '' : mode.value === 'Mono' ? '-mono' : '-reverse')
const palette = c => ({'--ink':c.colors[0], '--signal':c.colors[1], '--accent':c.colors[2], '--sheet':c.colors[3], '--face':'"'+c.type+' Variable"'})
</script>
<template>
  <div class="study">
    <div class="lead">
      <div>
        <div class="eyebrow">02 / 03 &nbsp; · &nbsp; Name and identity · Approved</div>
        <h1>A runner you can carry.</h1>
      </div>
      <p><strong>runfob was selected.</strong> The lowercase name, orange key fob and terminal prompt carry through to the <a href="/mockups.html">interface mockups</a>.</p>
    </div>
    <div class="candidates" role="group" aria-label="Compare names">
      <button v-for="(c,i) of choices" :key="c.id" :style="palette(c)" :aria-pressed="selected === i" @click="selected=i">
        <img :src="'/brand/'+c.id+'.svg'" alt="">
        <span><strong>{{c.title}}</strong><small>{{c.detail}}</small></span>
        <b aria-hidden="true">{{selected === i ? '●':'○'}}</b>
      </button>
    </div>
    <div :style="palette(item)" class="focus" aria-live="polite">
      <section class="board" :class="{reversed:mode==='Dark'}" :aria-label="item.title+' identity'">
        <div class="bar">
          <span>Mark &amp; wordmark</span>
          <div class="modes" role="group" aria-label="Logo variant">
            <button v-for="variant of ['Color','Mono','Dark']" :aria-pressed="mode===variant" :key="variant" @click="mode=variant">{{variant}}</button>
          </div>
        </div>
        <div class="lockup">
          <img :src="'/brand/'+item.id+suffix+'.svg'" :alt="item.detail">
          <span>{{item.id}}</span>
        </div>
        <div class="size-row">
          <span v-for="size of [16,32,64]" :key="size">
            <img :width="size" :height="size" :src="'/brand/'+item.id+(mode!=='Color'?suffix:item.id==='bootjay' && size===16?'-small':'')+'.svg'" alt="">
            {{size}} px
          </span>
          <a :href="'/brand/'+item.id+suffix+'.svg'" download>Save SVG ↓</a>
        </div>
      </section>
      <section class="rationale">
        <div class="eyebrow">{{item.spoken}} · {{item.type}} + IBM Plex Mono</div>
        <h2>{{item.line}}</h2>
        <p>{{item.desc}}</p>
        <p><strong>Tradeoff.</strong> {{item.caveat}}</p>
        <div class="command"><code>{{item.id}} setup</code><code>{{item.id}}.sandwich.farm</code></div>
        <div class="colors">
          <div v-for="color in item.colors" :key="color"><i :style="{background:color}"></i>{{color}}</div>
        </div>
      </section>
    </div>
    <section class="research">
      <div>
        <div class="eyebrow">What makes it distinct</div>
        <h2>Run GitHub Actions jobs from a USB drive.</h2>
      </div>
      <div>
        <p>Lead with that sentence until the name is familiar. Then explain the routine. Prepare the drive on your own computer, unlock it at boot and manage workers at the machine.</p>
        <p><a href="https://github.com/Rightbracket/usb-gha-runner/blob/ac451b4265b9a31dd61b892da9df00759cfd18de/README.md">Another Debian USB runner already exists.</a> Its instructions use an image writer and a web panel or configuration files. Our proposed differences are guided setup, an encrypted profile, local keyboard and gamepad controls, and an explicit signal when RAM boot makes removal safe.</p>
        <p><a href="/market.html">Read the market comparison →</a></p>
      </div>
    </section>
    <section class="research sketches">
      <div>
        <div class="eyebrow">First studies</div>
        <h2>Three ways to show portability</h2>
        <p>The jay carries the connector in its wing. The key fob puts it in a pocket. The rabbit puts the emphasis on movement.</p>
        <p>These are AI-generated concept studies. The color and single-ink marks above are separately drawn SVGs. Select each name to inspect its small sizes.</p>
        <a href="/brand/concept-prompt.txt" target="_blank" rel="noopener">View the image prompt ↗</a>
      </div>
      <a href="/brand/concepts.png" target="_blank" rel="noopener"><img src="/brand/concepts.png" loading="lazy" width="1536" height="1024" alt="Six ink studies in two rows, showing a crested jay with a USB wing, a key fob with a chevron and a bounding rabbit with USB ears."></a>
    </section>
    <section class="research evidence">
      <div>
        <div class="eyebrow">Search record · 21 Dec 2026</div>
        <h2>What the searches found</h2>
        <p>No exact match surfaced in runner products for any of the three names. No domain, repository or package has been reserved.</p>
      </div>
      <div>
        <table>
          <thead><tr><th>Exact name</th><th v-for="c in choices" :key="c.id">{{c.title}}</th></tr></thead>
          <tbody>
            <tr><th>GitHub repositories</th><td v-for="c in choices" :key="c.id"><a :href="'https://github.com/search?q='+c.id+'+in%3Aname+fork%3Atrue&type=repositories'">0 hits</a></td></tr>
            <tr><th>Package names¹</th><td v-for="c in choices" :key="c.id">0 hits</td></tr>
            <tr><th>EUIPO · direct query</th><td v-for="c in choices" :key="c.id"><a :href="'https://euipo.europa.eu/eSearch/#basic/1+1+1+1/100+100+100+100/'+c.title">0 hits</a></td></tr>
            <tr><th>USPTO · wordmark</th><td>0 hits</td><td>0 hits</td><td>0 hits</td></tr>
            <tr><th>Domain records</th><td v-for="c in choices" :key="c.id">None²</td></tr>
          </tbody>
        </table>
        <small>¹ Exact unscoped names at npm, crates.io, PyPI and Homebrew formulae. ² Registry lookups for .com and .dev returned 404. The proposed subdomains returned no DNS match. <a href="/brand/checks.json" download>Download the lookup record.</a></small>
        <p>We checked joined and spaced spellings in both the <a href="https://tmsearch.uspto.gov/">US</a> and EU databases. <a href="https://www.mcpvp.com/%40BootJay">BootJay</a> is a gaming handle. <a href="https://www.runpod.io/">Runpod</a> and <a href="https://github.com/jitsecurity">Jit</a> already operate in developer tools.</p>
        <p>An exact search can miss similar names, unregistered uses and other countries. The <a href="https://www.uspto.gov/trademarks/search/comprehensive-clearance-search-similar-trademarks">USPTO explains the broader checks</a> needed for trademark clearance.</p>
      </div>
    </section>
  </div>
</template>
<style scoped>
@import '@fontsource-variable/manrope/wght.css';
@import '@fontsource-variable/space-grotesk/wght.css';
@import '@fontsource-variable/outfit/wght.css';
.study { padding: clamp(42px,4.2vw,72px) 0 0 }
.lead { display:grid; grid-template-columns: 1.4fr 1fr; gap:5%; align-items:end; margin-bottom: 36px }
.lead h1 { font-size:clamp(2.6rem,4.3vw,3.8rem); margin:12px 0 0; letter-spacing:-.05em; line-height:1.04 }
.lead p { color:var(--muted); font-size:1.03rem; line-height:1.5 }
.lead strong { color:var(--text); font-weight:600 }
.candidates { display:grid; grid-template-columns: repeat(3,minmax(0,1fr)); gap:15px; margin:0 0 20px }
.candidates button { display:flex; text-align:left; gap:16px; padding: 18px; border-radius:7px; color:var(--ink); align-items:center; background:#fff; transition:background .1s }
.candidates button img { width:clamp(42px,4.1vw,64px); flex-shrink:0 }
.candidates button:hover,.candidates button[aria-pressed=true] { background:var(--sheet); border-color:var(--ink) }
.candidates button[aria-pressed=true] { box-shadow:inset 0 0 0 1px var(--ink) }
.candidates strong { font-family:var(--face); letter-spacing:-.04em; font-weight:760; display:block; font-size:1.22rem; line-height:1.2 }
.candidates small { display:block; margin-top:4px; font-size:.84rem; line-height:1.35; color:var(--muted) }
.candidates button b { margin-left:auto; align-self:flex-start; font-size:.87rem; line-height:1.4; font-weight:500 }
.focus { display:grid; gap:0; grid-template-columns: 1.45fr 1fr; border:1px solid var(--line); border-radius:8px; overflow:hidden; background:white }
.board { display:flex; flex-direction:column; justify-content:space-between; color:var(--ink); background:var(--sheet); padding:22px 26px; min-width:0 }
.bar,.size-row,.size-row span,.modes,.lockup { display:flex; align-items:center }
.bar,.size-row { justify-content:space-between; font:500 .72rem/1.5 var(--mono); gap:14px }
.bar>span { text-transform:uppercase; letter-spacing:.06em }
.modes { gap:3px }
.modes button { border:1px solid transparent; padding:5px 9px; border-radius:4px }
.modes button:hover { border-color:currentColor; background:none }
.modes button[aria-pressed=true] { background:var(--ink); color:var(--sheet) }
.lockup { justify-content:center; gap:3%; padding: 10% 2% 13%; user-select:none }
.lockup img { width:26%; max-width:142px }
.lockup span { font:800 clamp(3.2rem,6.1vw,5.75rem)/.98 var(--face); letter-spacing:-.048em; padding-bottom:.09em }
.size-row { justify-content:flex-start; gap:clamp(12px,2.1vw,32px) }
.size-row span { gap: 9px }
.size-row a { color:inherit; margin-left:auto }
.reversed { background:var(--ink); color:#fff }
.reversed .modes button[aria-pressed=true] { background:var(--sheet); color:var(--ink) }

.rationale { display:flex; flex-direction:column; padding:clamp(23px,2.75vw,39px); min-width:0 }
.rationale .eyebrow { color:var(--ink); font-size:.7rem; letter-spacing:.04em }
.rationale h2,.research h2 { font-size:clamp(1.7rem,2.25vw,2.16rem); margin:14px 0 18px; letter-spacing:-.036em }
.rationale h2 { font-family:var(--face); font-weight:720; color:var(--ink) }
.rationale p,.research p { margin-bottom:16px; line-height:1.55; color:#34463a }
.rationale p { font-size:.94rem }
.command { display:flex; justify-content:space-between; font:500 .76rem/1.5 var(--mono); flex-wrap:wrap; gap:8px; margin-top:auto; padding-top:9px; color:var(--ink) }
.command code { font:inherit }
.colors { display:flex; gap:5px; font:500 .7rem var(--mono); margin-top:18px }
.colors div { flex:1 }
.colors i { display:block; width:100%; height:24px; border:1px solid #0001; border-radius:2px; margin:0 0 7px }
.research { display:grid; grid-template-columns:.73fr 1.27fr; gap:9%; padding:48px 0 36px; border-bottom:1px solid var(--line) }
.research h2 { font-size:clamp(1.85rem,2.6vw,2.37rem); max-width:20ch }
.research:last-child { border-bottom:0; padding-bottom:0 }
.sketches img { width:100%; height:auto; display:block; border-radius:4px }
.sketches a { font-size:.94rem }
.evidence table { width:100%; border-collapse:collapse; font-size:.9rem; margin-bottom:14px }
.evidence th,.evidence td { border-bottom:1px solid var(--line); padding:10px 12px; text-align:right }
.evidence th:first-child { text-align:left }
.evidence th { font-weight:550 }
.evidence thead th { background:var(--pale) }
.evidence small { display:block; font-size:.86rem; line-height:1.55; color:var(--muted); margin:16px 0 22px }
@media(max-width:1030px) {
  .focus { grid-template-columns:1.15fr 1fr }
  .candidates button { gap:10px; padding:14px }
  .size-row span { flex-direction:column; align-items:flex-start }
  .size-row { align-items:flex-end }
  .lead,.research { gap:5% }
}
@media(max-width:860px) {
  .lead,.research { display:block }
  .lead h1 { margin-bottom:18px }
  .lead p { max-width:62ch }
  .candidates button { align-items:center }
  .candidates button b,.candidates button small { display:none }
  .focus { display:block }
  .size-row { gap:32px }
  .size-row span { flex-direction:row;align-items:center }
  .lockup span { font-size:clamp(3.2rem,11vw,5.2rem) }
  .lockup { padding:9% 0 11% }
  .sketches img { margin-top:28px }
}
@media(max-width:590px) {
  .candidates { gap:7px; margin-bottom:12px }
  .candidates button { display:grid; justify-items:center; gap:7px; text-align:center; padding:12px 0; min-height:44px }
  .candidates strong { font-size:1.02rem }
  .candidates button img { width:36px }
  .board { padding:16px }
  .bar,.size-row { font-size:.69rem; gap:10px }
  .bar>span { font-size:0 }
  .bar>span:before { content:'Logo'; font-size:.71rem }
  .lockup { padding:13% 0 15% }
  .lockup span { font-size:11.5vw }
  .size-row span { flex-direction:column; align-items:center; gap:5px }
  .size-row { align-items:flex-end }
  .size-row a { align-self:center }
  .rationale {padding:20px}
  .colors {font-size:.64rem}
  .research {padding:32px 0 22px}
  .evidence th,.evidence td {padding:9px 3px; font-size:.79rem}
}
@media(prefers-reduced-motion:reduce) {.candidates button {transition:none}}
</style>
