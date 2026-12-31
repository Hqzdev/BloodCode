// End-to-end launch. Reuse only the disposable Rune profile, without a running service.
import {spawn} from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import {nativeBinary,profile} from './host.mjs'
import assert from 'node:assert/strict'
import {setTimeout as delay} from 'node:timers/promises'
const [stableDir,devDir,nativeDir,out,n='30']=process.argv.slice(2)
assert(out&&!fs.existsSync(out),'Use a fresh directory and the dev desktop folder created by desktop.mjs')
const root=path.resolve(out)
fs.mkdirSync(root,{recursive:true})
const runs=[],csv=path.join(root,'cold.csv')
fs.writeFileSync(csv,'variant,trial,frame.first.presented,server.answered,content.live,wall\n')
for(const [name,dir] of Object.entries({stable:stableDir,dev:devDir,rust:nativeDir})){
  const folder=path.resolve(dir),ctx=await profile(path.join(root,name))
  const gui=path.join(folder,(name==='rust'||fs.existsSync(path.join(folder,'BloodCode.exe')))?nativeBinary(folder,'gui'):'opencode-desktop.exe')
  const version=fs.readFileSync(path.join(folder,fs.existsSync(path.join(folder,'bloodcode-server.version'))?'bloodcode-server.version':'opencode-cli.version'),'utf8').trim()
  runs.push({ctx,name,gui,version,folder})
}
for(let i=-1;i<Number(n);i++){
  const r=(i+3)%3
  for(const {ctx,name,gui,version,folder} of runs.slice(r).concat(runs.slice(0,r))){
    const fd=fs.openSync(path.join(ctx.root,'gui.log'),'a')
    const start=performance.now()
    const child=spawn(gui,['--live','--launch-trace','trace.jsonl','--launch-trace-quit','380'],{env:ctx.env,cwd:ctx.root,windowsHide:true,stdio:['ignore','ignore',fd]})
    fs.closeSync(fd)
    const timeout=setTimeout(()=>child.kill(),20000)
    const exit=await new Promise((r,j)=>child.once('exit',r).once('error',j))
    clearTimeout(timeout)
    const elapsed=performance.now()-start
    const meta=JSON.parse(fs.readFileSync(ctx.registration))
    assert.equal(meta.url,'http://127.0.0.1:'+ctx.p)
    assert.equal(meta.version,version)
    const headers={authorization:'Basic '+Buffer.from('opencode:'+meta.password).toString('base64')}
    const info=await (await fetch(meta.url+'/api/info',{headers,redirect:'error',signal:AbortSignal.timeout(3000)})).json()
    assert.equal(info.pid,meta.pid)
    assert.equal(info.version,version)
    // This randomly assigned port, credential and registration were all created in the fresh test profile.
    if(name==='rust'||fs.existsSync(path.join(folder,'BloodCode.exe'))){
      await fetch(meta.url+'/api/dispose',{method:'POST',headers,redirect:'error',signal:AbortSignal.timeout(5000)})
    }else process.kill(meta.pid)
    for(let j=0;j<150;j++){
      try{process.kill(meta.pid,0)}catch{break}
      await delay(20)
    }
    assert.throws(()=>process.kill(meta.pid,0))
    // A forced stop leaves a stale registration in the reference service. Do not benchmark recovery time.
    if(fs.existsSync(ctx.registration)){
      assert.equal(JSON.parse(fs.readFileSync(ctx.registration)).pid,meta.pid)
      fs.renameSync(ctx.registration,ctx.registration+'.closed.'+i)
    }
    assert.equal(exit,0)
    const trace=JSON.parse(fs.readFileSync(path.join(ctx.root,'trace.jsonl'),'utf8').trim().split('\n').at(-1))
    const marks=trace.marks_ns
    assert(marks['server.answered']&&marks['content.live'])
    const line=[name,i,...['frame.first.presented','server.answered','content.live'].map(k=>marks[k]/1e6),elapsed]
    if(i>=0)fs.appendFileSync(csv,line.join(',')+'\n')
    console.log(line.join(','))
  }
}
