// Use the same launch trace points, a private profile per app and a warm service.
import {spawn} from 'node:child_process'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import {profile,service} from './host.mjs'
const [original,serviceA,desktop,serviceB,folder,n='15']=process.argv.slice(2)
assert(folder&&!fs.existsSync(folder)&&Number(n)>0,'Expected GUI-A server-A GUI-B server-B fresh-directory [runs]')
const root=path.resolve(folder)
fs.mkdirSync(root,{recursive:true})
const csv=path.join(root,'desktop.csv')
const keys=['frame.first.presented','server.answered','content.live','pixels.stable']
fs.writeFileSync(csv,['variant','trial',...keys].join(',')+'\n')
const runs=[]
try{
  for(const [name,exe,backend] of [['OpenCode',original,serviceA],['BloodCode',desktop,serviceB]]){
    const ctx=await profile(path.join(root,name))
    const s=await service(backend,ctx,{OPENCODE_NATIVE_TRACE:'1'})
    runs.push({ctx,name,gui:path.resolve(exe),s})
  }
  for(let i=-1;i<Number(n);i++){
    for(const {name,gui,ctx,s} of (i%2?[...runs].reverse():runs)){
      const log=fs.openSync(path.join(ctx.root,'gui.log'),'a')
      const file=path.join(ctx.root,'trace-'+i+'.jsonl')
      const child=spawn(gui,['--live','--launch-trace',file,'--launch-trace-quit','650'],
        {cwd:ctx.root,env:ctx.env,windowsHide:true,stdio:['ignore','ignore',log]})
      fs.closeSync(log)
      const timeout=setTimeout(()=>child.kill(),25000)
      try { assert.equal(await new Promise((r,j)=>child.once('exit',r).once('error',j)),0) }
      finally { clearTimeout(timeout) }
      const marks=JSON.parse(fs.readFileSync(file,'utf8').trim().split('\n').at(-1)).marks_ns
      assert.equal(JSON.parse(fs.readFileSync(ctx.registration)).pid,s.pid)
      assert(marks['content.live']&&marks['server.answered'])
      const line=[name,i,...keys.map(k=>marks[k]?marks[k]/1e6:'')].join(',')
      if(i>=0)fs.appendFileSync(csv,line+'\n')
      console.log(line)
    }
  }
}finally{for(const {s} of runs) await s.close()}
