<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref } from 'vue'
import { useRouter, withBase } from 'vitepress'
import { data } from './search.data.js'

const emit = defineEmits(['open'])
const router = useRouter()
const search = ref()
const list = ref()
const open = ref(false)
const query = ref('')
const selected = ref(0)
let previous

const results = computed(() => {
  const phrase = query.value.toLowerCase().trim()
  if (!phrase) return data
  const words = phrase.split(/\s+/)
  const score = g => {
    if (g.name.toLowerCase().startsWith(phrase)) return 4
    if (g.keys.includes(phrase)) return 3
    if (words.every(w => g.keys.includes(w))) return 2
    return words.every(w => g.text.includes(w) || g.keys.includes(w)) ? 1 : 0
  }
  return data.filter(score).sort((a, b) => score(b) - score(a))
})

function show() {
  emit('open')
  open.value = true
  selected.value = 0
  list.value.scrollTop = 0
}
function hide() {
  query.value = ''
  open.value = false
  selected.value = 0
}
function dismiss() {
  search.value.blur()
  previous?.focus()
  previous = null
}
function choose(result) {
  if (!result) return
  search.value.blur()
  const url = withBase(result.path)
  if (location.pathname === url) {
    document.getElementById('guide').focus()
    window.scrollTo(0, 0)
  } else router.go(url)
}
async function move(by) {
  if (!open.value) show()
  const count = results.value.length
  if (!count) return
  selected.value = (selected.value + by + count) % count
  await nextTick()
  list.value.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
}
function shortcut(e) {
  if (e.altKey || e.ctrlKey || e.metaKey || e.defaultPrevented || e.key !== '/') return
  if (e.target.closest('input, textarea, [contenteditable]')) return
  e.preventDefault()
  previous = document.activeElement
  search.value.focus()
}
onMounted(() => window.addEventListener('keydown', shortcut))
onUnmounted(() => window.removeEventListener('keydown', shortcut))
</script>

<template>
  <div class="finder" role="search">
    <svg viewBox="0 0 20 20" aria-hidden="true"><circle cx="8.5" cy="8.5" r="6"/><path d="m13 13 4.5 4.5"/></svg>
    <input ref="search" v-model="query" type="text" role="combobox" placeholder="Search docs" aria-label="Search docs"
      autocomplete="off" spellcheck="false" aria-autocomplete="list" aria-controls="results" :aria-expanded="open"
      :aria-activedescendant="open && results.length ? 'result-' + selected : undefined"
      @focus="show" @click="show" @input="show" @blur="hide"
      @keydown.down.prevent="move(1)" @keydown.up.prevent="move(-1)"
      @keydown.enter.prevent="choose(results[selected])" @keydown.esc.prevent.stop="dismiss">
    <kbd aria-hidden="true">/</kbd>
    <div v-show="open" class="matches">
      <div id="results" ref="list" role="listbox" aria-label="Guides">
        <div v-for="(result, i) of results" :id="'result-' + i" :key="result.slug" role="option"
          :aria-selected="selected === i" @mousedown.prevent @click="choose(result)">
          <span>{{ result.name }}</span><small>{{ result.chapter }}</small>
        </div>
      </div>
      <p v-if="!results.length" role="status">No guide found. Try “USB” or “worker”.</p>
    </div>
  </div>
</template>
