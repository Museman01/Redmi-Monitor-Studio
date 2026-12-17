import type {WindowsDisplay} from './device'

type Resolution = {width:number;height:number}
const connectors = new Set(['HDMI','DisplayPort','DisplayPort (USB4)','eDP','internal','DVI','VGA','Miracast','virtual','indirect'])
const colorModes = new Set(['sdr','wcg','hdr','unknown'])

function positiveU32(value:number|undefined|null):value is number {
  return typeof value==='number' && Number.isInteger(value) && value>0 && value<=0xffffffff
}

function resolution(value:Resolution|null|undefined) {
  return value && positiveU32(value.width) && positiveU32(value.height)
    ? {width:value.width,height:value.height} : null
}

export function displayReport(displays:WindowsDisplay[],observedAtUtc:string) {
  return {
    schema:1, kind:'windows_display_snapshot', observedAtUtc,
    // Project individual allowed values, not the native payload. Do not include
    // device names/paths, output IDs, raw error text or HDR confirmation bindings.
    displays:displays.map((d,index)=>{
      const signal=d.signal
      const rate=signal?.signalRefresh
      const color=d.color
      const hdr=color.hdrSupported
      const colorReadStatus=color.api==='advanced_color_2'?'current':
        color.api==='legacy_advanced_color'?'limited':color.api==='unavailable'||color.error?'unavailable':'unknown'
      return {
        output:index+1,
        desktopResolution:resolution(signal?.desktopResolution),
        signalResolution:resolution(signal?.signalResolution),
        signalRefresh:rate && positiveU32(rate.numerator) && positiveU32(rate.denominator)
          ? {numerator:rate.numerator,denominator:rate.denominator} : null,
        connector:signal?.connector && connectors.has(signal.connector)?signal.connector:null,
        colorMode:colorModes.has(color.mode)?color.mode:'unknown',
        bitsPerChannel:positiveU32(color.bitsPerChannel) && color.bitsPerChannel<=64?color.bitsPerChannel:null,
        hdrSupported:typeof hdr==='boolean'?hdr:null,
        hdrControl:color.hdrControl && typeof color.hdrControl.enabled==='boolean'?'available':'read_only',
        colorReadStatus,
      }
    }),
  }
}
