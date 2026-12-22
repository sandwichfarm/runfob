import '@fontsource-variable/space-grotesk/wght.css'
import '@fontsource-variable/ibm-plex-sans/wght.css'
import '@fontsource/ibm-plex-mono/latin-400.css'
import '@fontsource/ibm-plex-mono/latin-500.css'
import './manual.css'
import Layout from './Layout.vue'
import SetupPath from './SetupPath.vue'

export default {
  Layout,
  enhanceApp({ app }) {
    app.component('SetupPath', SetupPath)
  }
}
