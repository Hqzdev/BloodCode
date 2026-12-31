// Build the Windows and web app icons directly from the BloodCode tile geometry.
// Run with Node 24. No input images or platform rasterizers are needed.
import { deflateSync, crc32 } from 'node:zlib'
import fs from 'node:fs'
import { fileURLToPath } from 'node:url'
import path from 'node:path'
const dir = fileURLToPath(new URL('../apps/desktop/assets/bloodcode', import.meta.url))
fs.mkdirSync(dir, {recursive:true})
function uint(n) {
  const b=Buffer.alloc(4)
  b.writeUInt32BE(n)
  return b
}
function chunk(type,data) {
  const block=Buffer.concat([Buffer.from(type),data])
  return Buffer.concat([uint(data.length),block,uint(crc32(block))])
}
function png(side,pixels) {
  const header=Buffer.concat([uint(side),uint(side),Buffer.from([8,6,0,0,0])])
  return Buffer.concat([Buffer.from('89504e470d0a1a0a','hex'),chunk('IHDR',header),
    chunk('IDAT',deflateSync(pixels,{level:9})),chunk('IEND',Buffer.alloc(0))])
}
const clamp=x=>Math.min(1,Math.max(0,x))
const mix=(a,b,t)=>a.map((v,i)=>v+(b[i]-v)*clamp(t))
function rect(x,y,halfWidth,halfHeight,r=0) {
  const a=Math.abs(x)-halfWidth+r,b=Math.abs(y)-halfHeight+r
  return Math.hypot(Math.max(0,a),Math.max(0,b))+Math.min(0,Math.max(a,b))-r
}
// Match the OpenCode icon's four by five mark, with a one-unit white rim.
const unit=70
const frame=(x,y)=>rect(x,y,2*unit,2.5*unit)
function sample(x,y,maskable) {
  const rim=maskable ? -6 : rect(x,y,252,252,106)
  if(rim>0)return null
  // An illuminated red enamel face with a darker lower-right corner.
  let c=mix([255,57,73],[215,6,42],(y+220+x*.35)/460)
  c=mix(c,[105,1,23],Math.pow(clamp((x+y+28)/442),1.35)*.9)
  if(rim>-5)c=mix(c,y>0?[103,0,21]:[255,161,157],.36)
  // Keep all four corners of the white mark within the PWA safe circle.
  if(maskable){x/=.88;y/=.88}
  const outside=frame(x,y),inside=rect(x,y,unit,1.5*unit)
  const shadow=Math.max(0,frame(x,y-13))
  c=mix(c,[67,0,11],.60*Math.exp(-shadow/12))
  if(outside>0)return c
  if(inside<=0){
    const t=(y+1.5*unit)/unit
    let face=t>=1?mix([165,7,32],[104,0,17],(t-1)/2):mix([205,12,44],[248,30,53],t)
    if(t>=1&&t<1.06)face=mix(face,[245,63,73],.32)
    const inset=Math.min(-inside,t*unit/1.8)
    return mix(face,[60,0,14],.54*Math.exp(-inset/7))
  }
  const face=mix([255,255,255],[255,246,247],(y+45)/220)
  if(rect(x,y,unit+5,1.5*unit+5)<=0)return mix(face,[201,141,152],.12+.62*clamp((5-y)/110))
  if(outside> -5)return mix(face,[213,172,179],.57*clamp((y+120)/240))
  return face
}
function render(n,maskable=false){
  const k=n>=128?3:6
  const buf=Buffer.alloc((4*n+1)*n)
  for(let y=0;y<n;y++)for(let x=0;x<n;x++){
    let r=0,g=0,b=0,alpha=0
    for(let j=0;j<k;j++)for(let i=0;i<k;i++){
      const v=sample((x+(i+.5)/k)*512/n-256,(y+(j+.5)/k)*512/n-256,maskable)
      if(v){r+=v[0];g+=v[1];b+=v[2];alpha++}
    }
    if(!alpha)continue
    const off=y*(4*n+1)+1+x*4
    buf[off]=Math.round(r/alpha);buf[off+1]=Math.round(g/alpha)
    buf[off+2]=Math.round(b/alpha);buf[off+3]=Math.round(alpha*255/(k*k))
  }
  return png(n,buf)
}
const sizes=[16,20,24,32,40,48,64,96,128,256]
const header=Buffer.alloc(6+sizes.length*16)
header.writeUInt16LE(1,2);header.writeUInt16LE(sizes.length,4)
let offset=header.length
const frames=sizes.map((n,i)=>{
  const image=render(n)
  const o=6+16*i
  header[o]=header[o+1]=n%256
  header.writeUInt16LE(1,o+4);header.writeUInt16LE(32,o+6)
  header.writeUInt32LE(image.length,o+8);header.writeUInt32LE(offset,o+12)
  offset+=image.length
  if(n===32)fs.writeFileSync(path.join(dir,'tray.png'),image)
  return image
})
fs.writeFileSync(path.join(dir,'icon.ico'),Buffer.concat([header,...frames]))
fs.writeFileSync(path.join(dir,'app.png'),render(512))

const web=fileURLToPath(new URL('../apps/web/pwa/icons',import.meta.url))
fs.mkdirSync(web,{recursive:true})
for(const n of [32,96,180,192,512]){
  const name=n===180?'apple-touch-icon':(n<100?'favicon-':'icon-')+n
  fs.writeFileSync(path.join(web,name+'.png'),render(n))
  if(n>=192)fs.writeFileSync(path.join(web,'maskable-'+n+'.png'),render(n,true))
}
