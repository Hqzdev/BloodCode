// Node 24+, Windows x64 or Apple Silicon. Use - to omit the middle executable and an empty results directory.
import {DatabaseSync} from 'node:sqlite'
import {execFileSync} from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import {service,profile} from './host.mjs'
import {create,replay,turn,ref} from './replay.mjs'
const [stable,dev,rust,out,n='30']=process.argv.slice(2)
assert(out,'node scripts/benchmark.mjs stable.exe dev.exe rust.exe new-directory [30]')
const root=path.resolve(out), rounds=Number(n)
assert(!fs.existsSync(root),'Use a fresh directory')
fs.mkdirSync(root,{recursive:true})
const data=path.join(root,'shared'),projects=Array.from({length:40},(_,i)=>path.join(data,'project'+i))
for(const p of projects)fs.mkdirSync(p,{recursive:true})
for(let i=0;i<80;i++){
  const folder=path.join(projects[0],'module_'+i)
  fs.mkdirSync(folder)
  for(let j=0;j<100;j++)fs.writeFileSync(path.join(folder,(j===0?'searchneedle':'code')+j+'.rs'),'fn main() {}\n')
}
const key=(tag,i)=>tag+'_'+String(i).padStart(26,'0')
const sid=key('ses',4799)
function seed(c){
  const db=new DatabaseSync(path.join(c.root,'data/opencode/opencode.db'))
  const p=db.prepare("INSERT INTO project(id,worktree,time_created,time_updated,time_active,sandboxes) VALUES(?,?,?,?,?,'[]')")
  const s=db.prepare("INSERT INTO session_v2(id,project_id,slug,directory,title,version,time_created,time_updated) VALUES(?,?,?,?,?,'0.1.0',?,?)")
  const m=db.prepare("INSERT INTO session_message(id,session_id,type,seq,time_created,time_updated,data) VALUES(?,?,?,?,?,?,?)")
  const part=db.prepare("INSERT INTO session_part(message_id,session_id,ordinal,type,time_created,time_updated,data) VALUES(?,?,0,'text',?,?,?)")
  db.exec('BEGIN IMMEDIATE')
  const base=1731111111000
  for(const [i,d] of projects.entries()){
    const project=String(i+1).padStart(40,'0'),dir=d.replaceAll('\\','/')
    p.run(project,dir,base,base,base)
    for(let j=0;j<120;j++){
      const k=i*120+j
      s.run(key('ses',k),project,'session-'+k,dir,'Bench session '+k,base+k,base+k)
    }
  }
  for(let i=0;i<10000;i++){
    const t=base+i,mid=key('msg',i),text='Entry '+i+' '+('measure '.repeat(40))
    const obj=i%2?{agent:'build',model:ref,time:{created:t,completed:t},finish:'stop',content:[]}:{time:{created:t},text}
    m.run(mid,sid,i%2?'assistant':'user',i,t,t,JSON.stringify(obj))
    if(i%2)part.run(mid,sid,t,t,JSON.stringify({type:'text',text}))
  }
  db.exec('COMMIT; PRAGMA wal_checkpoint(TRUNCATE)')
  db.close()
}
const variants=Object.entries(dev==='-'?{OpenCode:stable,BloodCode:rust}:{stable,dev,rust}).map(([name,exe])=>({name,exe:path.resolve(exe)}))
const rotate=i=>variants.slice(i%variants.length).concat(variants.slice(0,i%variants.length))
const log=path.join(root,'samples.csv')
fs.writeFileSync(log,'variant,metric,trial,value\n')
const rows=[]
function record(v,m,i,x){
  rows.push([v.name,m,i,x])
  fs.appendFileSync(log,[v.name,m,i,x].join(',')+'\n')
}
function stats(list){
  const ids=list.map(v=>v.s.pid).join(',')
  if(process.platform==='darwin'){
    const rows=execFileSync('/bin/ps',['-p',ids,'-o','pid=,rss=,time='],{encoding:'utf8'}).trim().split('\n')
    const processes=rows.map(line=>{
      const [pid,rss,duration]=line.trim().split(/\s+/)
      const seconds=duration.split(':').reduce((a,b)=>a*60+Number(b),0)
      assert(Number.isFinite(seconds)&&Number(rss)>0)
      return {pid:Number(pid),rss:Number(rss)*1024,cpu:seconds*1000}
    })
    return list.map(v=>processes.find(x=>x.pid===v.s.pid))
  }
  const script='Get-Process -Id '+ids+' | ForEach-Object { [pscustomobject]@{pid=$_.Id;rss=$_.WorkingSet64;peak=$_.PeakWorkingSet64;privateBytes=$_.PrivateMemorySize64;cpu=$_.TotalProcessorTime.TotalMilliseconds} } | ConvertTo-Json -Compress'
  const processes=JSON.parse(execFileSync('powershell.exe',['-NoProfile','-NonInteractive','-Command',script],{windowsHide:true,encoding:'utf8'}))
  return list.map(v=>processes.find(x=>x.pid===v.s.pid))
}
const loc='location%5Bdirectory%5D='+encodeURIComponent(projects[0])
const jobs=[
  ['info','/api/info',x=>x.pid>0],
  ['projects','/api/project',x=>x.length>=40],
  ['sessions500','/api/session?parentID=null&archived=false&order=desc&limit=500',x=>x.data.length===500&&x.data[0].id===sid&&!!x.cursor.next],
  ['history80','/api/session/'+sid+'/message?order=desc&limit=80',x=>x.data.length===80&&x.data.some(m=>m.id===key('msg',9999)&&m.content?.[0]?.text.startsWith('Entry 9999 '))],
  ['find','/api/fs/find?'+loc+'&type=file&limit=50&query=searchneedle',x=>x.data.length===50&&x.data.every(e=>e.path.endsWith('searchneedle0.rs'))],
  ['list100','/api/fs/list?'+loc+'&path=module_0',x=>x.data.length===100],
]
async function request(v,job,i,metric){
  const [name,url,check]=job
  const start=performance.now(),result=await v.s.call(url),elapsed=performance.now()-start
  assert(check(result),v.name+' '+name+' '+(result.data?.length??result.length)+' '+JSON.stringify(result).slice(0,340))
  if(i>=0) record(v,metric??name,i,elapsed)
}
const fixture=await replay()
try{
  for(const v of variants){
    v.ctx=await profile(path.join(root,v.name))
    fixture.setup(v.ctx)
    const s=await service(v.exe,v.ctx)
    console.log(v.name,s.info.version,'fresh',s.ms)
    record(v,'emptyBoot',0,s.ms)
    await s.close()
    seed(v.ctx)
  }
  for(let i=-1;i<rounds;i++){
    for(const v of rotate(i+3)){
      v.s=await service(v.exe,v.ctx)
      try{
        if(i>=0)record(v,'start',i,v.s.ms)
        await request(v,jobs[4],i,'firstFind')
      }finally{await v.s.close()}
    }
    if(i%5===0)console.log('startup',i)
  }
  for(const v of variants){
    v.s=await service(v.exe,v.ctx)
    for(let i=0;i<3;i++)for(const job of jobs)await request(v,job,-1)
  }
  const initial=stats(variants)
  for(let i=0;i<rounds;i++)for(const job of jobs)for(const v of rotate(i))await request(v,job,i)
  const after=stats(variants)
  for(const [k,v] of variants.entries()){
    for(const metric of ['rss','peak','privateBytes'])if(after[k][metric]!=null)record(v,metric+'MiB',0,after[k][metric]/1048576)
    record(v,'readCpuMs',0,after[k].cpu-initial[k].cpu)
  }
  for(let i=-1;i<rounds;i++){
    for(const width of [1,4,8])for(const v of rotate(i+3)){
      const ids=await Promise.all(Array.from({length:width},()=>create(v.s,projects[0])))
      const n=fixture.count(),start=performance.now()
      await Promise.all(ids.map(id=>turn(v.s,id)))
      const elapsed=performance.now()-start
      assert(fixture.count()-n>=width,'Expected provider requests')
      if(i>=0)record(v,'batch'+width,i,elapsed)
    }
    if(i%5===0)console.log('chat',i)
  }
  const last=stats(variants)
  variants.forEach((v,k)=>{
    if(last[k].peak!=null)record(v,'totalPeakMiB',0,last[k].peak/1048576)
    record(v,'chatCpuMs',0,last[k].cpu-after[k].cpu)
  })
}finally{
  for(const v of variants)await v.s?.close()
  fixture.close()
}
const summary={}
for(const metric of new Set(rows.map(x=>x[1]))){
  summary[metric]={}
  for(const {name} of variants){
    const arr=rows.filter(r=>r[0]===name&&r[1]===metric).map(r=>r[3]).sort((a,b)=>a-b)
    const middle=arr.length>>1
    summary[metric][name]={n:arr.length,median:(arr[middle]+arr[(arr.length-1)>>1])/2,p95:arr[Math.ceil(.95*arr.length)-1]}
  }
}
fs.writeFileSync(path.join(root,'summary.json'),JSON.stringify(summary,null,2))
console.table(Object.fromEntries(Object.entries(summary).map(([k,x])=>[k,Object.fromEntries(Object.entries(x).map(([name,r])=>[name,+r.median.toFixed(3)]))])))
