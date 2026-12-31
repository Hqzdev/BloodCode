import {service,profile} from './host.mjs'
import {create,replay,turn} from './replay.mjs'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {setTimeout as delay} from 'node:timers/promises'
import {DatabaseSync} from 'node:sqlite'
const [exe,root]=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Use an empty new directory')
const ctx=await profile(root),fixture=await replay()
fixture.setup(ctx)
const dir=path.join(ctx.root,'project'),loc='location%5Bdirectory%5D='+encodeURIComponent(dir)
const waitFor=async check=>{
  for(let i=0;i<350;i++){let r=await check();if(r)return r;await delay(15)}
  throw Error('Timeout: '+check)
}
let s
try{
  fs.writeFileSync(path.join(dir,'hello world.txt'),'Привет')
  execFileSync('git',['init','--quiet'],{cwd:dir,windowsHide:true})
  s=await service(exe,ctx)
  const {call,raw}=s
  assert.equal((await raw('/api/info','GET',undefined,{headers:{}})).status,401)
  assert.equal((await raw('/api/info','GET',undefined,{headers:{origin:'https://example.invalid'}})).status,401)
  assert.equal((await raw('/api/not-supported')).status,501)
  console.log('OK authentication and unsupported requests')
  const ac=new AbortController()
  const events=[]
  const reader=(async()=>{
    const r=await raw('/api/event','GET',undefined,{signal:ac.signal})
    let buf=''
    for await(const bytes of r.body.pipeThrough(new TextDecoderStream())){
      buf+=bytes
      while(buf.includes('\n\n')){
        const end=buf.indexOf('\n\n'),line=buf.slice(0,end)
        buf=buf.slice(end+2)
        if(line.startsWith('data: '))events.push(JSON.parse(line.slice(6)))
      }
    }
  })().catch(e=>{if(!ac.signal.aborted)console.error(e)})
  await waitFor(()=>events[0]?.type==='server.connected')
  const locData=await call('/api/location?'+loc)
  assert.equal(locData.directory,dir)
  const sid=await create(s,dir)
  const p='/api/session/'+sid
  await call(p,'PATCH',{title:'Привет'})
  assert.equal((await call(p)).data.title,'Привет')
  await call(p,'PATCH',{archived:true})
  assert.equal((await call('/api/session?archived=false')).data.length,0)
  await call(p,'PATCH',{archived:false})
  await turn(s,sid)
  await waitFor(()=>events.some(e=>e.type==='session.execution.succeeded'))
  assert.equal(events.filter(e=>e.type==='session.text.delta').map(e=>e.data.delta).join(''),'OK replay')
  const seq=events.filter(e=>e.durable?.aggregateID===sid).map(e=>e.durable.seq)
  assert.deepEqual(seq,Array.from(seq.keys()))
  const last=await call(p+'/message?limit=1&order=desc')
  assert.equal(last.data[0].content[0].text,'OK replay')
  const prev=await call(p+'/message?limit=1&cursor='+last.cursor.next)
  assert.equal(prev.data[0].type,'user')
  assert.equal((await call(p+'/message?limit=1&cursor='+prev.cursor.previous)).data[0].id,last.data[0].id)
  const fork=(await call(p+'/fork','POST',{before:last.data[0].id})).data.id
  assert.equal((await call('/api/session/'+fork+'/message')).data.length,1)
  await call('/api/session/'+fork,'DELETE')
  assert.equal((await raw('/api/session/'+fork)).status,404)
  console.log('OK sessions, SSE, SQLite, archive, cursor traversal, fork and delete')
  const exported=(await call('/api/experimental/session/'+sid+'/export')).data
  const imported=(await call('/api/experimental/session/import','POST',exported)).data.id
  const importedPath='/api/session/'+imported
  assert.equal((await call(importedPath+'/context')).data.length,2)
  assert.equal((await call(importedPath+'/generate','POST',{prompt:'offline'})).data.text,'OK replay')
  await call(importedPath+'/synthetic','POST',{text:'note'})
  assert.equal((await call(importedPath+'/context')).data.at(-1).text,'note')
  console.log('OK export/import, standalone generation, synthetic message')
  const cmd=(await call('/api/shell?'+loc,'POST',{command:'Write-Output NativeCommand'})).data
  const sp='/api/shell/'+cmd.id
  await waitFor(async()=>(await call(sp+'?'+loc)).data.status==='exited')
  assert((await call(sp+'/output?'+loc)).data.output.includes('NativeCommand'))
  await call(sp+'?'+loc,'DELETE')
  await call(importedPath+'/shell','POST',{command:'Write-Output LocalShell'})
  await waitFor(()=>events.some(e=>e.type==='session.shell.ended'))
  assert((await call(importedPath+'/message?order=desc')).data[0].output.output.includes('LocalShell'))
  console.log('OK explicit PowerShell invocation, output, session event')
  const slow='/api/session/'+await create(s,dir)
  await call(slow+'/prompt','POST',{text:'pause-for-cancel'})
  assert.equal((await raw(slow+'/prompt','POST',{text:'busy'})).status,409)
  await call(slow+'/interrupt','POST')
  await waitFor(()=>events.some(e=>e.type==='session.execution.interrupted'))
  console.log('OK interruption and overlapping prompt rejection')
  assert.equal(await (await raw('/api/fs/read/hello%20world.txt?'+loc)).text(),'Привет')
  assert.equal((await raw('/api/fs/read/..%2Fconfig%2Fopencode%2Fservice.json?'+loc)).status,400)
  assert.equal((await call('/api/fs/find?'+loc+'&query=hello')).data[0].path,'hello world.txt')
  assert.equal((await call('/api/vcs/status?'+loc)).data[0].status,'added')
  assert((await call('/api/vcs/diff?'+loc)).data[0].patch.includes('Привет'))
  await call('/api/experimental/fs/watch?'+loc,'POST',{path:'.'})
  const saved=await raw('/api/experimental/fs/write?'+loc+'&path=checked.txt','POST',null,{headers:{authorization:'Basic '+Buffer.from('opencode:'+JSON.parse(fs.readFileSync(ctx.registration)).password).toString('base64'),'content-type':'application/octet-stream'},body:'saved'})
  assert.equal(saved.status,200)
  assert.equal(fs.readFileSync(path.join(dir,'checked.txt'),'utf8'),'saved')
  await waitFor(()=>events.some(e=>e.type==='filesystem.changed'))
  await call('/api/experimental/fs/watch?'+loc,'DELETE',{path:'.'})
  console.log('OK path containment, Unicode read, file save/watch, search, Git status and diff')
  const dummy='offline-only-'+crypto.randomUUID()
  const cred=(await call('/api/credential','POST',{integrationID:'openai',value:{type:'key',key:dummy},label:'Temporary verification'})).data
  try{
    assert(!JSON.stringify(await call('/api/credential')).includes(dummy))
    assert((await call('/api/model')).data.some(m=>m.providerID==='openai'))
    await call('/api/credential/'+cred.id,'PATCH',{label:'Renamed'})
    await call('/api/credential/'+cred.id+'/activate','POST')
    assert.equal((await call('/api/credential')).data[0].label,'Renamed')
  }finally{await call('/api/credential/'+cred.id,'DELETE')}
  assert.equal((await call('/api/credential')).data.length,0)
  console.log('OK isolated credential add, masking, activate and delete')
  for(const decision of ['reject','once']){
    const id=await create(s,dir),prefix='/api/session/'+id
    const task=turn(s,id,'invoke-write')
    task.catch(()=>{})
    const perm=await waitFor(async()=>(await call(prefix+'/permission')).data[0])
    assert.equal(perm.action,'write')
    assert(!fs.existsSync(path.join(dir,'approved.txt')))
    await call(prefix+'/permission/'+perm.id+'/reply','POST',{decision})
    await task
    assert.equal(fs.existsSync(path.join(dir,'approved.txt')),decision==='once')
    const msg=(await call(prefix+'/message?order=desc')).data[0]
    assert.equal(msg.content[1].state.status,decision==='once'?'completed':'error')
  }
  assert.equal(fs.readFileSync(path.join(dir,'approved.txt'),'utf8'),'accepted')
  console.log('OK provider tool loop, deny then approve write')
  const reg=JSON.parse(fs.readFileSync(ctx.registration))
  const ws=async route=>{
    const socket=new WebSocket(reg.url.replace('http:','ws:')+route)
    socket.binaryType='arraybuffer'
    await new Promise((res,rej)=>{socket.onopen=res;socket.onerror=()=>rej(Error('Socket '+route.split('?')[0]))})
    if(process.env.NATIVE_COVERAGE)fs.appendFileSync(process.env.NATIVE_COVERAGE,'GET '+route.split('?')[0]+'\n')
    return socket
  }
  const pty=(await call('/api/pty?'+loc,'POST',{command:'cmd.exe',args:['/d','/q']})).data
  const endpoint='/api/pty/'+pty.id
  await call(endpoint+'?'+loc,'PUT',{size:{rows:32,cols:96}})
  const ticket=(await call(endpoint+'/connect-token?'+loc,'POST')).data.ticket
  const socket=await ws(endpoint+'/connect?'+loc+'&ticket='+ticket)
  let text=''
  socket.onmessage=e=>{
    const str=Buffer.from(e.data).toString()
    if(str.includes('\x1b[6n'))socket.send('\x1b[1;1R')
    text+=str
  }
  socket.send('\x1b[1;1R')
  await delay(120)
  socket.send('echo NATIVE_%PROCESSOR_ARCHITECTURE%\r')
  await waitFor(()=>text.includes('NATIVE_AMD64')).catch(e=>{console.log(JSON.stringify(text.slice(0,350)));throw e})
  socket.close()
  await call(endpoint+'?'+loc,'DELETE')
  console.log('OK ConPTY, authenticated WebSocket, resize, command and close')
  const mcp='/api/experimental/client-mcp'
  const tk=(await call(mcp+'/token?'+loc+'&name=sample','POST')).data.ticket
  const peer=await ws(mcp+'?'+loc+'&name=sample&ticket='+tk)
  peer.onmessage=e=>{
    const msg=JSON.parse(e.data)
    const tools=[{name:'echo',description:'Echo the test input',inputSchema:{type:'object',properties:{text:{type:'string'}}}}]
    const result=msg.method==='tools/call'?{content:[{type:'text',text:msg.params.arguments.text}]}:msg.method==='tools/list'?{tools}:{protocolVersion:'2025-06-18',capabilities:{tools:{}}}
    if(msg.id)peer.send(JSON.stringify({id:msg.id,jsonrpc:'2.0',result}))
  }
  await waitFor(async()=> (await call('/api/mcp?'+loc)).data.some(p=>p.name==='sample'))
  const mid=await create(s,dir),mp='/api/session/'+mid
  const roundtrip=turn(s,mid,'invoke-mcp')
  roundtrip.catch(()=>{})
  const asked=await waitFor(async()=>(await call(mp+'/permission')).data[0])
  assert.equal(asked.action,'mcp_sample_echo')
  await call(mp+'/permission/'+asked.id+'/reply','POST',{decision:'once'})
  await roundtrip
  const response=(await call(mp+'/message?order=desc')).data[0]
  assert(response.content[1].state.content[0].text.includes('MCP round trip'))
  peer.close()
  console.log('OK MCP initialization, tools/list and approved tools/call')
  ac.abort();await reader
  await call('/api/dispose','POST')
  await waitFor(()=>!fs.existsSync(ctx.registration))
  await s.close()
  // Reopen the same history with the new settings, leaving a conflicting legacy file.
  const old=path.join(ctx.root,'config/opencode')
  const current=path.join(ctx.root,'config/bloodcode')
  fs.mkdirSync(current,{recursive:true})
  fs.copyFileSync(path.join(old,'opencode.json'),path.join(current,'bloodcode.json'))
  fs.writeFileSync(path.join(old,'opencode.json'),JSON.stringify({provider:{},model:'unused/old'}))
  fs.renameSync(path.join(old,'service.json'),path.join(current,'service.json'))
  ctx.env.BLOODCODE_PROFILE=ctx.root
  ctx.env.OPENCODE_NATIVE_PROFILE=path.join(ctx.root,'unused-profile')
  delete ctx.env.OPENCODE_DISABLE_PROJECT_CONFIG
  for(const name of ['.opencode','.bloodcode']){
    const folder=path.join(dir,name,'commands')
    fs.mkdirSync(folder,{recursive:true})
    for(const cmd of ['shared',name.slice(1)]){
      fs.writeFileSync(path.join(folder,cmd+'.md'),'---\ndescription: '+name+'\n---\nTest')
    }
  }
  s=await service(exe,ctx)
  assert.equal(s.info.product,'BloodCode')
  assert.equal(path.normalize((await s.call('/api/config'))[0].path),current)
  assert.ok(!fs.existsSync(ctx.env.OPENCODE_NATIVE_PROFILE))
  const commands=(await s.call('/api/command?'+loc)).data
  for(const name of ['bloodcode','opencode','shared']){
    assert.equal(commands.find(c=>c.name===name)?.description,name==='opencode'?'.opencode':'.bloodcode')
  }
  await turn(s,await create(s,dir))
  console.log('OK BloodCode identity, profile, settings and project command precedence')
  assert.equal((await s.call(p+'/message?order=desc')).data[0].content[0].text,'OK replay')
  const db=new DatabaseSync(path.join(ctx.root,'data/opencode/opencode.db'),{readOnly:true})
  assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check,'ok')
  assert.equal(db.prepare('PRAGMA foreign_key_check').all().length,0)
  db.close()
  console.log('OK graceful shutdown, restart, retained history, SQLite integrity')
}finally{await s?.close();fixture.close()}
