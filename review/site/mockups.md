---
title: runfob · interactive mockups
description: Preview runfob setup, boot, workers, run history, settings, safe graphics, website and guides.
wide: true
---
<script setup>
import { defineAsyncComponent } from 'vue'
// Separate the interactive screens from VitePress's reduced hydration bundle.
// An inactive screen has no server-rendered elements for Vue to reuse.
const MockupStudio = defineAsyncComponent(() => import('./.vitepress/theme/MockupStudio.vue'))
</script>

<MockupStudio />
