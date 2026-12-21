<script setup>
import { computed, watch, ref } from 'vue'
import { useData, useRoute } from 'vitepress'
import { chapters } from './chapters.js'
const route = useRoute()
const { page } = useData()
const active = computed(() => chapters.findIndex(c => page.value.relativePath === c.slug + '.md'))
const fullWidth = computed(() => active.value === 0 || page.value.frontmatter.wide)
const nextPage = computed(() => chapters[(active.value + 1) % chapters.length])
const previous = computed(() => chapters[active.value - 1])
const showNav = ref(false)
const main = ref()
watch(() => route.path, () => {
  showNav.value = false
  main.value?.focus({ preventScroll: true })
})
</script>
<template>
  <a class="skip" href="#main">Skip to content</a>
  <header class="mast">
    <div class="width top">
      <a href="/" class="home"><span>sandwich.farm</span><i>/</i> Project review</a>
      <div class="stages"><a href="/" :aria-current="active >= 0 && active < 12 ? 'page' : undefined">01 &nbsp; Technical</a><a href="/brand.html" :aria-current="active >= 12 && active < 14 ? 'page' : undefined">02 &nbsp; Brand</a><a href="/mockups.html" :aria-current="active === 14 ? 'page' : undefined">03 &nbsp; Mockups</a></div>
      <button class="menu" :aria-expanded="showNav" aria-controls="sections" @click="showNav = !showNav">{{ showNav ? 'Close' : 'Contents' }} {{ showNav ? '−' : '+' }}</button>
    </div>
  </header>
  <div class="width layout" :class="{overview: fullWidth}">
    <nav id="sections" class="rail" :class="{open: showNav}" aria-label="Sections">
      <div class="eyebrow">Contents</div>
      <template v-for="(chapter,i) of chapters" :key="chapter.slug">
        <hr v-if="[2,4,9,12].includes(i)">
        <a :href="chapter.href" :aria-current="active === i ? 'page' : undefined" @click="showNav = false"><span>{{ chapter.number }}</span>{{ chapter.name }}</a>
      </template>
    </nav>
    <main id="main" ref="main" tabindex="-1">
      <div v-if="page.isNotFound" class="article"><h1>Page not found</h1><p><a href="/">Return to the review</a></p></div>
      <template v-else>
        <div v-if="active > 0 && !fullWidth" class="eyebrow intro">{{ chapters[active].number }} &nbsp; / &nbsp; {{ chapters[active].name }}</div>
        <Content :class="fullWidth ? 'overview-content' : 'article'" />
        <footer v-if="active > 0">
          <a v-if="previous" :href="previous.href">← {{ previous.name }}</a>
          <a :href="nextPage.href">{{ nextPage.name }} →</a>
        </footer>
      </template>
    </main>
  </div>
</template>
