import { mount, tick } from 'svelte'
import { offlinePreview, native, reportUiReady, signalOfflinePreviewReady } from './device'
import App from './App.svelte'
import AgentReadOnly from './AgentReadOnly.svelte'
import './app.css'
import './glass.css'

const mountPoint = document.getElementById('app')!
const readOnly = (globalThis as { __RMS_AGENT_READ_ONLY__?: unknown }).__RMS_AGENT_READ_ONLY__
if (typeof readOnly === 'boolean') mount(AgentReadOnly, {target: mountPoint, props: {ready: readOnly}})
else mount(App, { target: mountPoint })

// Two animation frames after the first mounted controls are available. This is
// a render-ready proxy, not a compositor presentation timestamp.
void tick().then(()=>{
  requestAnimationFrame(()=>requestAnimationFrame(()=>{
    const ready=performance.now()
    performance.mark('rms-ui-ready')
    if(offlinePreview) void signalOfflinePreviewReady().catch(()=>{})
    else if(native && typeof readOnly !== 'boolean')void reportUiReady(ready).catch(()=>{})
  }))
})
