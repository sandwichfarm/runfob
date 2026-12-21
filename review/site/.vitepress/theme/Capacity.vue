<script setup>
import { reactive, computed } from 'vue'
import { scenarios, controls, estimate } from './capacity.mjs'
const values = reactive({ ...scenarios[0] })
const result = computed(() => estimate(values))
const active = s => controls.every(([key])=>s[key] === values[key])
const scale = computed(() => Math.max(4, ...result.value.limits.map(([,n])=>n)))
</script>

<template>
  <div class="calculator">
    <div class="presets" role="group" aria-label="Example machines">
      <button v-for="s of scenarios" :key="s.title" :aria-pressed="active(s)" @click="Object.assign(values, s)">{{s.title}}</button>
    </div>
    <div class="calc-body">
      <div class="inputs">
        <label v-for="[key,name,min,max,step,unit] of controls" :key="key">
          <span>{{name}} <b>{{ values[key] }}{{unit}}</b></span>
          <input v-model.number="values[key]" :aria-label="name" :aria-valuetext="values[key]+unit" type="range" :min="min" :max="max" :step="step"/>
        </label>
      </div>
      <div class="outcome">
        <div class="eyebrow">Estimated capacity</div>
        <div role="status" aria-atomic="true">
          <strong>{{ result.count }} {{ result.count === 1 ? 'worker' : 'workers' }}</strong>
          <span>Limited by {{ result.bound.toLowerCase().replace('cpu','CPU') }}</span>
          <div class="warning" v-for="message of result.messages" :key="message">{{message}}</div>
        </div>
        <div v-for="[name,slots] of result.limits" :key="name" class="limit">
          <span>{{name}}</span><span class="meter"><i :style="{width: 100*slots/scale+'%'}"></i></span><b>{{slots}}</b>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.calculator { margin-block: 28px 36px; border: 1px solid var(--line); background: white; border-radius: 6px; overflow: hidden }
.presets { display: flex; padding: 14px; gap: 7px; flex-wrap: wrap; border-bottom: 1px solid var(--line) }
.presets button { font-size: .88rem; padding: 7px 12px; border-radius: 4px; font-weight: 550; line-height: 1.3 }
.presets button[aria-pressed=true] { background: var(--green); color: white; border-color: var(--green) }
.calc-body { display: grid; grid-template-columns: 1.05fr 1fr; line-height: 1.4; font-size: .94rem }
.inputs,.outcome { padding: clamp(14px,2.4vw,27px) }
.inputs { display: grid; gap: 15px }
.inputs label { display: block }
label span,.limit { display: flex; align-items: center; justify-content: space-between; gap: 8px }
b { font: 500 .87rem var(--mono); white-space: nowrap }
input { display: block; width: 100%; margin: 4px 0 0; height: 22px; cursor: pointer }
.outcome { background: var(--pale); display: flex; flex-direction: column; justify-content: center }
.outcome strong { display: block; font-size: clamp(1.9rem, 3.2vw, 2.7rem); color: var(--text); letter-spacing: -.05em; font-weight: 550 }
.outcome [role=status] { margin: 3px 0 18px }
.warning { color: #80420d; margin-top: 10px; font-size: .9rem }
.limit { margin-block: 6px; font-size: .85rem }
.limit span:first-child { width: 85px }
.limit b { width: 2ch; text-align: right }
.meter { display: block; height: 7px; background: #d3ded3; flex: 1 }
.meter i { display: block; height: 100%; background: var(--green) }
@media(max-width: 620px) { .calc-body { grid-template-columns: 1fr } }
</style>
