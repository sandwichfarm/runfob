export const origin = 'https://runfob.sandwich.farm'
export const repository = 'https://github.com/sandwichfarm/runfob'
export const title = 'runfob — GitHub Actions from a USB drive'
export const description = 'Boot a spare PC from your own USB drive. Unlock runfob to start self-hosted GitHub Actions runners for trusted jobs in private repositories.'
export const platforms = [
  { id: 'mac', name: 'macOS', shell: 'Shell', command: 'curl -fsSL ' + origin + '/get | sh' },
  { id: 'linux', name: 'Linux', shell: 'Shell', command: 'wget -qO- ' + origin + '/get | sh' },
  { id: 'windows', name: 'Windows', shell: 'PowerShell 7', command: 'curl.exe -fsSL ' + origin + '/ps | pwsh -' }
] as const
