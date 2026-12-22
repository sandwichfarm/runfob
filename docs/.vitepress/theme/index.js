import './manual.css'
import Layout from './Layout.vue'
import SetupPath from './SetupPath.vue'

export default {
  Layout,
  enhanceApp({ app }) {
    app.component('SetupPath', SetupPath)
  }
}
