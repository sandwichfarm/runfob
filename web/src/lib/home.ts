import { formattedSize, plan, type Sizes } from './plan'
import { registerPlanner } from './webmcp'

function clipboard(group: HTMLElement) {
  const hint = group.querySelector<HTMLElement>('[data-hint]')!
  const feedback = group.querySelector<HTMLElement>('[data-feedback]')!
  const buttons = group.querySelectorAll<HTMLButtonElement>('[data-copy]')
  let revision = 0
  let timer: number | undefined
  function reset() {
    revision++
    window.clearTimeout(timer)
    feedback.textContent = ''
    hint.hidden = false
    buttons.forEach(button => button.classList.remove('copied'))
  }
  for (const button of buttons) {
    button.hidden = false
    const target = button.form || button
    target.addEventListener(button.form ? 'submit' : 'click', async event => {
      event.preventDefault()
      reset()
      const current = revision
      const code = button.parentElement!.querySelector('code')!
      const command = code.textContent!
      try {
        await navigator.clipboard.writeText(command)
        if (revision !== current) return
        hint.hidden = true
        feedback.textContent = 'Command copied.'
        button.classList.add('copied')
        timer = window.setTimeout(reset, 3000)
      } catch {
        if (revision !== current) return
        const range = document.createRange()
        range.selectNodeContents(code)
        const selection = window.getSelection()
        selection?.removeAllRanges()
        selection?.addRange(range)
        hint.hidden = true
        feedback.textContent = selection?.toString() === command
          ? 'Command selected. Press Ctrl+C or ⌘C to copy.'
          : 'Select the command and copy it manually.'
      }
    })
  }
  return reset
}

const home = document.querySelector<HTMLElement>('.hero')!
const planner = document.querySelector<HTMLFormElement>('.plan')!
const openLink = document.querySelector<HTMLAnchorElement>('[data-open]')!
const backLink = document.querySelector<HTMLAnchorElement>('[data-back]')!
const sizes: Sizes | undefined = planner.dataset.sizes ? JSON.parse(planner.dataset.sizes) : undefined
const install = document.querySelector<HTMLElement>('#install')!
const resetInstall = clipboard(install)
const resetPlan = clipboard(planner)

function updatePlan() {
  resetPlan()
  const values = new FormData(planner)
  const { command, drive, boot, limit } = plan(
    values.getAll('tools'), values.get('delivery'), values.get('workers'), sizes
  )
  // Keep the two hyphens of each option together on narrow screens.
  planner.querySelector('code')!.replaceChildren(...command.split(/(--\w+)/).map(token => {
    if (!token.startsWith('--')) return token
    const option = document.createElement('span')
    option.textContent = token
    return option
  }))
  planner.querySelector('[data-workers]')!.textContent = limit === 'auto'
    ? 'Worker count depends on available CPU and RAM.'
    : 'Up to ' + limit + (limit === '1' ? ' worker' : ' workers') + ', if resources allow.'
  if (drive !== undefined && boot !== undefined) {
    planner.querySelector('[data-drive]')!.textContent = formattedSize(drive)
    planner.querySelector('[data-boot]')!.textContent = formattedSize(boot)
    const [usbPart, bootPart] = planner.querySelectorAll<HTMLElement>('.meter i')
    usbPart.style.flexGrow = String(drive)
    bootPart.style.flexGrow = String(boot)
    bootPart.hidden = boot === 0
  }
}

function showPage() {
  const showPlan = location.hash === '#plan'
  const wasPlanning = !planner.hidden
  planner.hidden = !showPlan
  home.hidden = showPlan
  openLink.hidden = showPlan
  backLink.hidden = !showPlan
  resetInstall()
  updatePlan()
  if (showPlan) {
    planner.querySelector<HTMLElement>('h1')!.focus({ preventScroll: true })
  } else if (location.hash === '#install') {
    install.querySelector<HTMLInputElement>('input:checked')!.focus({ preventScroll: true })
    install.scrollIntoView({ block: 'nearest' })
    return
  } else if (wasPlanning) {
    openLink.focus({ preventScroll: true })
  }
  if (showPlan || wasPlanning) window.scrollTo(0, 0)
}

openLink.href = '#plan'
install.addEventListener('change', resetInstall)
planner.addEventListener('change', updatePlan)
document.addEventListener('keydown', event => {
  if (!planner.hidden && event.key === 'Escape') location.hash = 'home'
})
window.addEventListener('hashchange', showPage)
window.addEventListener('pageshow', event => {
  if (event.persisted) showPage()
})
showPage()
void registerPlanner(sizes)
