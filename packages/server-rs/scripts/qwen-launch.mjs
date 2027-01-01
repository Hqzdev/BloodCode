import {spawn} from 'node:child_process'
import assert from 'node:assert/strict'
import path from 'node:path'
import fs from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'
import {profile} from './host.mjs'
const [oldDir,newDir,root]=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Pass the previous and current Windows folders and a fresh destination')
const folder=path.resolve(newDir)
const out=path.resolve(root)
fs.mkdirSync(out,{recursive:true})
const csv=path.join(out,'launch.csv')
fs.writeFileSync(csv,'build,round,service,first_frame_ms,api_answer_ms,live_content_ms\r\n')
for(let i=0;i<=5;i++)for(const name of i%2?['new','old']:['old','new']){
 const dir=name==='new'?folder:path.resolve(oldDir)
 const ctx=await profile(path.join(out,name+i))
 ctx.env.BLOODCODE_PROFILE=ctx.root
 const dest=path.join(ctx.root,'config/bloodcode')
 fs.mkdirSync(dest,{recursive:true})
 fs.renameSync(path.join(ctx.root,'config/opencode/service.json'),path.join(dest,'service.json'))
 fs.copyFileSync(path.join(folder,'qwen.example.json'),path.join(dest,'bloodcode.json'))
 let meta,headers
 try{
  for(const stage of ['cold','warm']){
   const f=stage+'.jsonl'
   const child=spawn(path.join(dir,'BloodCode.exe'),['--live','--launch-trace',f,'--launch-trace-quit','400'],{cwd:ctx.root,env:ctx.env,windowsHide:true,stdio:'ignore'})
   const exit=await new Promise((r,j)=>{const timer=setTimeout(()=>child.kill(),20000);child.once('exit',e=>{clearTimeout(timer);r(e)}).once('error',j)})
   const reg=JSON.parse(fs.readFileSync(ctx.registration))
   assert.equal(reg.url,'http://127.0.0.1:'+ctx.p)
   if(meta)assert.equal(meta.pid,reg.pid)
   headers={authorization:'Basic '+Buffer.from('opencode:'+reg.password).toString('base64')}
   const call=async u=>(await fetch(reg.url+'/api/'+u,{headers,redirect:'error',signal:AbortSignal.timeout(4000)})).json()
   assert.equal((await call('info')).pid,reg.pid)
   meta=reg
   assert.equal(exit,0)
   const agents=await call('agent')
   if(name==='new')assert.deepEqual(agents.data.map(a=>a.id),['agents','build','plan'])
   const m=JSON.parse(fs.readFileSync(path.join(ctx.root,f),'utf8').trim().split('\n').at(-1)).marks_ns
   const times=['frame.first.presented','server.answered','content.live'].map(k=>{assert(m[k]);return (m[k]/1e6).toFixed(2)})
   const row=[name,i,stage,...times].join(',')
   console.log(row)
   if(i)fs.appendFileSync(csv,row+'\r\n')
  }
 }finally{
  if(meta){assert((await fetch(meta.url+'/api/dispose',{headers,method:'POST',redirect:'error',signal:AbortSignal.timeout(4000)})).ok);await delay(120)}
 }
}
