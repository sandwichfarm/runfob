<template>
  <svg class="drive" viewBox="0 0 480 338" xmlns="http://www.w3.org/2000/svg" role="img" aria-labelledby="diagram-title diagram-desc">
    <title id="diagram-title">What goes on the USB drive</title>
    <desc id="diagram-desc">A schematic USB stick with three distinct regions. The boot system is read-only. The profile is encrypted. The toolkits can be loaded onto the drive or downloaded at boot.</desc>
    <defs>
      <pattern id="dots" width="13" height="13" patternUnits="userSpaceOnUse"><circle cx="2" cy="2" r=".83" fill="#91ab9e"/></pattern>
      <pattern id="hatch" width="5" height="5" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
        <rect width="5" height="5" fill="#edf1e9"/>
        <path d="M0 0V5" stroke="#92afa1" stroke-width="1.5"/>
      </pattern>
    </defs>
    <rect x="0" y="0" width="480" height="338" fill="url(#dots)" opacity=".55"/>
    <g fill="none" stroke="#a8b8ac" stroke-width="1">
      <path d="M10 250 438 36M48 309 472 97M178 78l271 135M43 149l274 137" stroke-dasharray="4 5"/>
    </g>
    <g stroke="#143f35" stroke-width="1.65" stroke-linejoin="round">
      <path d="M42 228l82 41 82-41v-28l-82-41-82 41z" fill="#dae4da"/>
      <path d="M42 200l82 41 82-41-82-41z" fill="#f3f6f1"/>
      <path d="M42 200v28l82 41v-28z" fill="#b0c5ba"/>
      <path d="M48 207v17l70 35v-17z" fill="#183d36"/>
      <path d="M53 210v6l60 30v-6z" fill="#a8bdaf" stroke="none"/>
      <path d="M78 192l15 7-14 7-15-7zm41 20 15 7-14 7-15-7z" fill="#507569"/>
      <path d="M100 171 324 59q10-5 20 0l82 41q10 5 10 14v24q0 11-11 16L202 266q-11 5-22 0l-79-40q-10-5-10-13v-28q0-9 9-14z" fill="#a9c5b5"/>
      <path d="M91 185q0 9 10 14l79 40q11 5 22 0l224-112q10-5 10-13v24q0 11-11 16L202 266q-11 5-22 0l-79-40q-10-5-10-13z" fill="#b2cbbc"/>
      <path fill="none" d="M191 241v27M91 199q0 9 10 14l79 40q11 5 22 0l224-112q10-5 10-13"/>
      <path d="M100 171 324 59q10-5 20 0l82 41q20 10 0 20L202 232q-11 6-22 1l-79-40q-22-11-1-22z" fill="#fbfcf8"/>
      <path d="M115 181l53-27 90 45-53 27z" fill="#aed4c2"/>
      <path d="M179 148l45-22 90 45-45 22z" fill="#17634c"/>
      <path d="M235 121l94-47q6-3 12 0l78 39-94 53z" fill="url(#hatch)" stroke-dasharray="4 3"/>
      <path d="M138 180l32-16 17 9-31 16zm31 16 31-16 17 9-31 16z" fill="#f5faf3"/>
      <g transform="translate(246 159) scale(1 .67) rotate(-30)" stroke-width="2.6" stroke="#fff">
        <path d="M-7 0v-6a7 7 0 0 1 14 0v6" fill="none"/>
        <rect x="-11" y="-1" width="22" height="14" rx="2" fill="#fff"/><path d="M0 3v6" stroke="#17634c"/>
      </g>
    </g>
    <g stroke="#124e3d" stroke-width="1.25" fill="none">
      <path d="M163 168V100H31M220 141V42H90M350 137V280H454"/>
      <g fill="#124e3d" stroke="#fff"><circle cx="163" cy="168" r="4.3"/><circle cx="220" cy="141" r="4.3"/><circle cx="350" cy="137" r="4.3"/></g>
    </g>
    <g class="figure-label" fill="#123d31">
      <text x="90" y="33">Encrypted profile</text>
      <text x="31" y="92">Read-only OS</text>
      <text x="454" y="301" text-anchor="end">Optional toolkits</text>
    </g>
  </svg>
</template>
