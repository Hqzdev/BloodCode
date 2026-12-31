// Measure Rune's internal startup marks with the service running. All profiles are disposable.
import {spawn} from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import {nativeBinary,profile,service} from './host.mjs'
import assert from 'node:assert/strict'
const [stableDir,devCli,nativeDir,out,n='30']=process.argv.slice(2)
assert(out&&!fs.existsSync(out),'Use a fresh directory')
const root=path.resolve(out),copy=path.join(root,'desktop')
fs.mkdirSync(copy,{recursive:true})
for(const name of ['opencode-desktop.exe','notification-icon.png'])fs.copyFileSync(path.join(stableDir,name),path.join(copy,name))
fs.copyFileSync(devCli,path.join(copy,'opencode-cli.exe'))
const runs=[]
const csv=path.join(root,'desktop.csv')
fs.writeFileSync(csv,'variant,trial,frame.first.presented,server.answered,content.live,pixels.stable,wall\n')
try{
  for(const [name,folder] of Object.entries({stable:stableDir,dev:copy,rust:nativeDir})){
    const ctx=await profile(path.join(root,name))
    const exe=path.resolve(folder,name==='rust'?nativeBinary(folder,'server'):'opencode-cli.exe')
    const s=await service(exe,ctx,{OPENCODE_NATIVE_TRACE:'1'})
    if(name==='dev')fs.writeFileSync(path.join(copy,'opencode-cli.version'),s.info.version)
    const gui=path.resolve(folder,name==='rust'?nativeBinary(folder,'gui'):'opencode-desktop.exe')
    runs.push({ctx,name,gui,s})
  }
  for(let i=-1;i<Number(n);i++){
    const r=(i+3)%3
    for(const {name,gui,ctx,s} of runs.slice(r).concat(runs.slice(0,r))){
      const fd=fs.openSync(path.join(ctx.root,'gui.log'),'a')
      const start=performance.now()
      const child=spawn(gui,['--live','--launch-trace','trace.jsonl','--launch-trace-quit','400'],{env:ctx.env,cwd:ctx.root,windowsHide:true,stdio:['ignore','ignore',fd]})
      fs.closeSync(fd)
      const timeout=setTimeout(()=>child.kill(),18000)
      const exit=await new Promise((r,j)=>child.once('exit',r).once('error',j))
      clearTimeout(timeout)
      const elapsed=performance.now()-start
      assert.equal(exit,0)
      const result=JSON.parse(fs.readFileSync(path.join(ctx.root,'trace.jsonl'),'utf8').trim().split('\n').at(-1))
      const marks=result.marks_ns
      assert.equal(JSON.parse(fs.readFileSync(ctx.registration)).pid,s.pid)
      assert(marks['content.live']&&marks['server.answered'])
      const line=[name,i,...['frame.first.presented','server.answered','content.live','pixels.stable'].map(k=>marks[k]?marks[k]/1e6:''),elapsed]
      if(i>=0)fs.appendFileSync(csv,line.join(',')+'\n')
      console.log(line.join(','))
    }
  }
}finally{for(const {s} of runs)await s.close()}
