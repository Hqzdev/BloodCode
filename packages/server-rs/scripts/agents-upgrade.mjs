// Exercise an actual pre-Agents profile, duplicate requests, worker failures and compatibility.
import {profile,service} from './host.mjs'
import {replay,create,turn,ref} from './replay.mjs'
import {spawnSync,execFileSync} from 'node:child_process'
import {setTimeout as delay} from 'node:timers/promises'
import path from 'node:path'
import fs from 'node:fs'
import assert from 'node:assert/strict'
const [previous,current,root]=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Use a fresh temporary profile')
const ctx=await profile(root), server=await replay()
server.setup(ctx)
const dir=path.join(ctx.root,'project')
const list=sid=>'/api/session/'+sid+'/message'
const url=sid=>'/api/session/'+sid+'/agent-runs?directory='+encodeURIComponent(dir)
const until=async f=>{for(let i=0;i<300;i++){const value=await f();if(value)return value;await delay(15)}throw Error('timeout '+f)}
let s
try{
  s=await service(previous,ctx)
  const sid=await create(s,dir)
  await turn(s,sid)
  const copy=await s.call(list(sid))
  await s.close()
  s=await service(current,ctx)
  assert.deepEqual(await s.call(list(sid)),copy)
  await assert.rejects(s.call('/api/session/'+sid+'/agent','POST',{agent:'missing'}))
  const team=async role=>(await s.call('/api/session','POST',{agent:role,location:{directory:dir},model:ref})).data.id
  const one=await team('team')
  const two=await team('explore')
  const start=(id,text='pause-for-cancel')=>s.call(url(id),'POST',{text,requestID:'req1'})
  const pending=async sid=>(await s.call(url(sid))).data[0]
  await start(one)
  await until(async()=> (await pending(one))?.steps===1)
  await start(two)
  await s.call('/api/session/'+two+'/interrupt','POST',{})
  await until(async()=> (await pending(two)).status==='cancelled')
  await until(async()=> (await pending(one)).status==='succeeded')
  const other=await team('team')
  await start(other)
  await until(async()=> (await pending(other)).steps===1)
  const pid=Number(execFileSync('powershell.exe',['-NoProfile','-Command',
    "Get-CimInstance -ClassName Win32_Process -Filter 'ParentProcessId = "+s.pid+"' | Where-Object {$_.CommandLine -match '--worker model$'} | Select-Object -ExpandProperty ProcessId"],{windowsHide:true,encoding:'utf8'}))
  assert(Number.isInteger(pid)&&pid>0)
  process.kill(pid)
  await until(async()=> (await pending(other)).status==='failed')
  const final=await team('explore')
  await start(final,'simple')
  const state=await until(async()=>{const r=await pending(final);return r.status==='succeeded'&&r})
  for(const id of [final,state.tasks[0].sessionID]){
    const messages=await until(async()=>{const r=(await s.call(list(id))).data;return r.find(x=>x.type==='assistant'&&!x.provisional)&&r})
    assert(messages.find(m=>m.type==='user').time.created<messages.find(m=>m.type==='assistant').time.created)
  }
  console.log('OK actual upgrade, old history unchanged, queued cancellation, active model failure and restart, message order')
  await s.close()
  s=await service(previous,ctx)
  assert.deepEqual(await s.call(list(sid)),copy)
  await turn(s,await create(s,dir))
  console.log('OK rollback to previous binary and successful new solo turn in disposable profile')
  for(const data of [{kind:'model',v:1,expires:Date.now()+30000},{kind:'tools',v:9,expires:Date.now()+30000},{kind:'tools',v:1,expires:0}]){
    const body=Buffer.from(JSON.stringify({...data,id:'test',body:{}}))
    const header=Buffer.alloc(4)
    header.writeUInt32LE(body.length)
    const result=spawnSync(path.resolve(current),['--worker','tools'],{input:Buffer.concat([header,body]),windowsHide:true,timeout:2000,encoding:'utf8'})
    assert(!result.stdout.includes('"result":'))
  }
  console.log('OK wrong channel, stale deadline and incompatible version produced no result')
}finally{
  await s?.close()
  server.closeAllConnections?.()
  server.close()
}
