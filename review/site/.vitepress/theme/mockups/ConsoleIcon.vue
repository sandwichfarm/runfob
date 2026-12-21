<script setup>
defineProps({name:String, size:{type:Number,default:18}})
const icons={
  activity:'M2 12h5l4-9 4 18 3-9h4',
  folder:'M3 5h7l2 3h9v12H3z M3 11h18',
  history:'M3 11a9 9 0 1 1 2 7M3 4v7h7M12 7v5l4 2',
  slots:'M3 5h18v5H3z M3 14h18v5H3z M6 7h1m-1 9h1',
  menu:'m6 9 6 6 6-6',
  previous:'m15 6-6 6 6 6',
  switch:'M4 8h16l-4-4M20 16H4l4 4',
  audio:'M3 9h4l5-4v14l-5-4H3z M16 8c2.5 2.5 2.5 5.5 0 8 M19 5c4.5 4 4.5 10 0 14',
  muted:'M3 9h4l5-4v14l-5-4H3z M16 9l6 6m-6 0 6-6',
  tune:'M3 7h3m5 0h10M3 17h10m5 0h3M11 7a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0ZM18 17a2.5 2.5 0 1 1-5 0 2.5 2.5 0 1 1 5 0Z',
  cpu:'M5 5h14v14H5z M9 9h6v6H9z M9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3m14-6h3m-3 6h3',
  ram:'M3 6h18v10H3z M6 16v2m4-2v2m4-2v2m4-2v2M7 10v2m5-2v2m5-2v2',
  next:'m9 6 6 6-6 6',
  left:'M20 12H4m7-7-7 7 7 7',
  close:'m6 6 12 12M18 6 6 18',
  pause:'M7 5h3v14H7zM14 5h3v14h-3z',
  play:'M7 4v16l12-8z',
  eth:'M3 5h18v14H3zM7 9h10v5h-2v2H9v-2H7z',
  network:'M13 18H4L8 14M4 18l4 4M11 6h9l-4-4M20 6l-4 4',
  plug:'M6 9h12v10q0 3-3 3H9q-3 0-3-3ZM8 9V2h8v7m-5-3V5m2 1V5',
  host:'M3 4h18v13H3zM12 17v3M7 20h10',
  branch:'M6 6a2 2 0 1 1 0-4 2 2 0 1 1 0 4Zm0 16a2 2 0 1 1 0-4 2 2 0 1 1 0 4Zm12-12a2 2 0 1 1 0-4 2 2 0 1 1 0 4ZM6 6v12m12-8v1q0 4-6 4t-6 3',
  check:'m4 12 5 5 11-11',
  down:'M12 3v18l-6-6m6 6 6-6',
  up:'M12 21V3l-6 6m6-6 6 6',
  power:'M12 3v9m-5-7a9 9 0 1 0 10 0',
  clock:'M12 21a9 9 0 1 1 0-18 9 9 0 1 1 0 18ZM12 7v5l3 2'
}
</script>
<template>
  <svg :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false"><path :d="icons[name]"/></svg>
</template>
