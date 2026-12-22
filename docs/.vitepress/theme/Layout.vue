<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue'
import { useData, withBase } from 'vitepress'
import { groups, guides } from '../guides.mjs'
import SearchBox from './SearchBox.vue'

const { page } = useData()
const index = computed(() => guides.findIndex(g => page.value.relativePath === g.slug + '.md'))
const guide = computed(() => guides[index.value])
// Keep optional topics in the sidebar while the page links follow a first setup.
const nextStep = { connect: 'prepare', prepare: 'boot', boot: 'first-job', 'first-job': 'workers', webusb: 'prepare' }
const priorStep = { prepare: 'connect', boot: 'prepare', 'first-job': 'boot', workers: 'first-job', webusb: 'install' }
const prev = computed(() => guides.find(g => g.slug === priorStep[guide.value?.slug]) ?? guides[index.value - 1])
const next = computed(() => guides.find(g => g.slug === nextStep[guide.value?.slug]) ?? guides[(index.value + 1) % guides.length])
const menu = ref(false)
const ready = ref(false)
const main = ref()
const nav = ref()
const toggle = ref()
const copyNotice = ref('')
let copyTimer

function closeMenu() {
  if (menu.value) {
    menu.value = false
    toggle.value.focus()
  }
}
async function toggleMenu() {
  menu.value = !menu.value
  if (menu.value) {
    await nextTick()
    const active = nav.value.querySelector('[aria-current]') ?? nav.value.querySelector('a')
    active.focus()
  }
}
function revealGuide() {
  const active = nav.value.querySelector('[aria-current]')
  if (!active || !nav.value.clientHeight) return
  const gap = active.getBoundingClientRect().bottom - nav.value.getBoundingClientRect().bottom
  if (gap > 0) nav.value.scrollTop += gap + 24
}
async function copyCode(event) {
  const button = event.target.closest('button.copy')
  if (!button) return
  const code = button.parentElement.querySelector('pre code')
  if (!code) return
  try {
    await navigator.clipboard.writeText(code.textContent.trimEnd())
    button.classList.add('copied')
    copyNotice.value = 'Copied to clipboard'
  } catch {
    const range = document.createRange()
    range.selectNodeContents(code)
    const selection = window.getSelection()
    selection.removeAllRanges()
    selection.addRange(range)
    copyNotice.value = 'Text selected. Use your device’s Copy command.'
  }
  clearTimeout(copyTimer)
  copyTimer = setTimeout(() => {
    main.value?.querySelectorAll('button.copied').forEach(el => el.classList.remove('copied'))
    copyNotice.value = ''
  }, 3000)
}
watch(() => page.value.relativePath, async () => {
  menu.value = false
  copyNotice.value = ''
  await nextTick()
  // A reader may already be typing a new search while the next guide loads.
  if (!document.activeElement?.matches('[role="combobox"]')) main.value.focus({ preventScroll: true })
  revealGuide()
})
onMounted(() => {
  ready.value = true
  revealGuide()
})
onUnmounted(() => clearTimeout(copyTimer))
</script>

<template>
  <div class="manual" :class="{ ready }" @keydown.esc="closeMenu">
    <a class="skip" href="#guide" @click="main.focus()">Skip to guide</a>
    <header>
      <div class="book-head">
        <div class="masthead">
          <a class="wordmark" href="https://runfob.sandwich.farm/" aria-label="runfob home">
            <img alt="" :src="withBase('/runfob.svg')" width="34" height="34">runfob
          </a>
          <a class="docs-link" :href="withBase('/')">Docs</a>
        </div>
        <button ref="toggle" class="contents-toggle" aria-controls="contents" :aria-expanded="menu" @click="toggleMenu">
          <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M2 5h16M2 10h16M2 15h16"/></svg>
          {{ menu ? 'Close' : 'Guides' }}
        </button>
        <SearchBox @open="menu = false" />
        <a class="repo" href="https://github.com/sandwichfarm/runfob">GitHub
          <svg viewBox="0 0 20 20" aria-hidden="true"><path d="M4 16 16 4M5 4h11v11"/></svg>
        </a>
      </div>
    </header>

    <div class="book-body">
      <nav id="contents" ref="nav" :class="{ expanded: menu }" aria-label="Documentation">
        <section v-for="[chapter] in groups" :key="chapter" class="chapter">
          <h2>{{ chapter }}</h2>
          <a v-for="g in guides.filter(item => item.chapter === chapter)" :key="g.slug" :href="withBase(g.path)"
            :aria-current="g === guide ? 'page' : undefined" @click="menu = false">{{ g.name }}</a>
        </section>
      </nav>

      <main id="guide" ref="main" tabindex="-1" @click="copyCode">
        <template v-if="guide">
          <p class="trail">{{ guide.chapter }} <span aria-hidden="true">/</span> {{ guide.name }}</p>
          <Content class="article" />
          <nav class="pagination" aria-label="Related guides">
            <a v-if="prev" :href="withBase(prev.path)" rel="prev">
              <span aria-hidden="true">←</span> {{ prev.name }}
            </a>
            <a class="forward" :href="withBase(next.path)" rel="next">
              <span v-if="!prev" class="next-label">Next</span>
              {{ next.name }} <span aria-hidden="true">→</span>
            </a>
          </nav>
          <div class="source-links">
            <a :href="withBase('/' + guide.slug + '.md')" target="_blank" rel="noopener" type="text/markdown">Read as Markdown</a>
            <a :href="'https://github.com/sandwichfarm/runfob/blob/main/docs/' + guide.slug + '.md'">View on GitHub ↗</a>
          </div>
        </template>
        <div v-else class="article">
          <p class="trail">404</p>
          <h1>Guide not found</h1>
          <p><a :href="withBase('/')">Start with your first runner</a> or pick a guide from the menu.</p>
        </div>
      </main>
    </div>
    <p role="status" class="notice">{{ copyNotice }}</p>
  </div>
</template>
