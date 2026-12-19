import { mount, tick } from 'svelte'
import { offlinePreview, native, reportUiReady, signalOfflinePreviewReady } from './device'
import App from './App.svelte'
import './app.css'
import './glass.css'

mount(App, { target: document.getElementById('app')! })

// Two animation frames after the first mounted controls are available. This is
// a render-ready proxy, not a compositor presentation timestamp.
void tick().then(()=>{
  requestAnimationFrame(()=>requestAnimationFrame(()=>{
    const ready=performance.now()
    performance.mark('rms-ui-ready')
    if(offlinePreview) void signalOfflinePreviewReady().catch(()=>{})
    else if(native)void reportUiReady(ready).catch(()=>{})
  }))
})
