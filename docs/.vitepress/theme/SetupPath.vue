<script setup>
import { withBase } from 'vitepress'
</script>

<template>
  <div class="schematic" aria-label="Setup sequence" role="group">
    <a :href="withBase('/connect.html')">
      <svg viewBox="0 0 152 108" aria-hidden="true">
        <path class="shadow" d="m7 81 94-13 47 17-92 18Z"/>
        <path fill="#ded6c9" d="m15 17 81-9q4-.5 5 4l9 54-84 13-14-57q-1-4 3-5Z"/>
        <path fill="#fffdf7" d="M17 20 99 10l10 55-81 12Z"/>
        <path class="case" d="m22 24 73-9 8 45-72 11Z"/>
        <path stroke="#fff5e7" stroke-width="3.5" d="m38 37 8 5-6 7m13-1 13-2"/>
        <path stroke="#f6bd63" stroke-width="3" d="m41 57 9-1.5m6-1 24-3.5"/>
        <path fill="#d4cabb" d="m26 78 82-13 32 12v5L57 97 26 83Z"/>
        <path fill="#fffdf7" d="m26 78 83-14 31 13-83 15Z"/>
        <path fill="#ded6c9" d="m41 78 65-10 15 5-64 11Z"/>
        <path d="m49 79 60-10m-56 12 61-10m-41 15 15-3 5 2-15 3Z" stroke-width="1.1"/>
      </svg>
      <span>Connect GitHub</span>
    </a>
    <a :href="withBase('/prepare.html')">
      <svg viewBox="0 0 152 108" aria-hidden="true">
        <path class="shadow" d="m8 85 81-45 54 12-84 48Z"/>
        <path fill="#b9b2a7" d="m88 31 26-15 26 12v13l-28 17-24-11Z"/>
        <path fill="#fffefa" d="m88 31 27-16 25 13-28 17Z"/>
        <path fill="#292522" d="m105 29 6-4 6 3-6 4Zm11 6 6-4 5 3-6 4Z"/>
        <path fill="#b93312" d="m24 67 62-35 29 13v15L58 94q-6 3-12 0l-20-10q-4-2-4-8v-6Z"/>
        <path fill="#ef4c24" d="M25 64 79 31q6-4 11-2l22 11q6 3 1 7L58 81q-6 4-12 1L25 72q-7-4 0-8Z"/>
        <ellipse cx="42" cy="68" rx="8" ry="4.3" fill="#89290e"/>
        <path fill="#fff8e9" stroke="none" d="m58 51 9-5 25 2-6 15-10 5 6-15Z"/>
        <path stroke="#3b3630" stroke-width="6" d="M38 68C20 66 8 76 10 82s12 9 23 6"/>
        <path stroke="#fff5e7" stroke-width="2.5" d="M38 68C20 66 8 76 10 82s12 9 23 6"/>
      </svg>
      <span>Write USB</span>
    </a>
    <a :href="withBase('/first-job.html')">
      <svg viewBox="0 0 152 108" aria-hidden="true">
        <path class="shadow" d="m6 82 66-15 72 14-50 20Z"/>
        <path fill="#bfb8ad" d="M45 73v9l-13 3v3l31 5 13-5v-2l-15-3v-9Z"/>
        <path fill="#eee7da" d="m11 18 6-3 84 9q4 .5 4 5v47l-6 4-88-13Z"/>
        <path fill="#fffefa" d="m11 18 88 9v53L11 68Z"/>
        <path class="case" d="m16 23 78 8v42l-78-10Z"/>
        <path stroke="#fff5e7" stroke-width="2.8" d="m26 36 7 6-7 4m13-1 10 1"/>
        <path stroke="#f6bd63" stroke-width="3" d="m26 54 13 1.5m7 .5 11 1.5"/>
        <path fill="#cdc4b9" d="m91 43 21-9 28 4v44l-20 11-29-4Z"/>
        <path fill="#fffdf7" d="m91 43 21-10 28 4-20 10Z"/>
        <path fill="#f3eddf" d="m91 43 29 4v46l-29-4Z"/>
        <circle fill="#ef4c24" cx="105" cy="57" r="4"/>
        <path d="m97 73 16 2m-16 3 16 2m-16 3 16 2M125 66l10-5m-10 10 10-5m-10 10 10-5m-10 10 10-5"/>
      </svg>
      <span>Boot &amp; run</span>
    </a>
  </div>
</template>
