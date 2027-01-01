// Local API integration scenarios. Uses a private throwaway profile and a deterministic streaming provider.
import {profile,service} from './host.mjs'
import http from 'node:http'
import {execFileSync} from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import {setTimeout as wait} from 'node:timers/promises'
import {DatabaseSync} from 'node:sqlite'
const [exe,root,count='0']=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Use a fresh profile')
const ctx=await profile(root)
const d=path.join(ctx.root,'project'), file=path.join(d,'demo.json'), loc='?directory='+encodeURIComponent(d)
const provider=http.createServer(async(req,res)=>{
  let buf=''
  for await(const b of req)buf+=b
  const {messages,model}=JSON.parse(buf)
  const sys=messages.find(m=>m.role==='system')?.content
  const role=String(sys).match(/BloodCode (\w+)/)?.[1]
  const goal=messages.find(m=>m.role==='user')?.content
  const n=messages.filter(m=>m.role==='tool').length
  const delegate=(agent,description,prompt,dependsOn=[])=>['subagent',{agent,description,prompt,scope:'.',dependsOn}]
  let call=null,text='OK replay'
  if(goal==='write'&&!n)call=['write',{path:'demo.json',content:'{"ready":true}'}]
  if(goal==='verify'&&!n)call=['check',{path:'demo.json',kind:'json'}]
  if(goal==='read'&&!n)call=['read',{path:'demo.json'}]
  if(goal==='read'&&n)text=JSON.stringify(messages.at(-1).content)
  if(goal==='blocked'&&!n)call=['shell',{command:'exit 1'}]
  if(goal==='environment'&&!n)call=['read',{path:'.env'}]
  if(goal==='network'&&!n)call=['webfetch',{url:'http://127.0.0.1:1/'}]
  if(goal==='mcp'&&!n)call=['mcp_sample_echo',{text:'denied'}]
  if(goal==='external'&&!n)call=['check',{path:'demo.json',kind:'exec',command:'exit 1'}]
  if(goal==='plan-write'&&!n)call=delegate('implement','forbidden','write')
  if(goal==='cycle'&&!n)call=delegate('explore','later','read',['later'])
  if(goal==='loop')call=['read',{path:'.env'}]
  if(goal==='delegate'&&!n)call=delegate('explore','search','read')
  if(goal==='timeout'&&!n)call=delegate('explore','wait','slow')
  if(goal==='slow')await wait(1600)
  if(goal==='reserve'&&!n)call=delegate('explore','second','simple')
  if(goal==='overspend'&&!n)call=delegate('explore','cost','read')
  if(goal==='patch')call=[delegate('implement','change','write'),delegate('review','review diff','inspect',['change']),delegate('verify','test','verify',['change'])][n]
  if(goal==='retry-fail'&&!n)call=delegate('explore','wait','slow')
  if(goal==='nested'&&!n)call=delegate('explore','nested','nested')
  if(goal==='outside'&&!n)call=['read',{path:'../outside.txt'}]
  if(goal==='link'&&!n)call=['read',{path:'via/outside.txt'}]
  if(goal==='deny'&&!n)call=['write',{path:'demo.json',content:'declined'}]
  if(goal==='repeat'&&!n)call=['read',{path:'demo.json'}]
  if(goal==='repeat'&&n===1)call=['read',{path:'demo.json'}]
  if(goal==='many')call=delegate('explore','task'+n,'inspect'+n)
  if(model==='text'){
    call=null
    text=goal==='invalid'?'Example {"name":"write","input":{}}':JSON.stringify({answer:'structured OK'})
  }
  res.writeHead(200,{'content-type':'text/event-stream'})
  function send(delta,finish_reason=null){
    res.write('data: '+JSON.stringify({id:'chatcmpl-test',model,object:'chat.completion.chunk',created:1711000000,choices:[{index:0,delta,finish_reason}],...(finish_reason?{usage:{prompt_tokens:goal==='overspend'?66000:goal==='reserve'&&!n?61400:12,completion_tokens:4,total_tokens:16}}:{})})+'\n\n')
  }
  send({role:'assistant',content:''})
  if(call)send({tool_calls:[{index:0,id:'call_'+(goal==='repeat'?0:n),type:'function',function:{name:call[0],arguments:JSON.stringify(call[1])}}]})
  else send({content:text})
  send({},call?'tool_calls':'stop')
  res.end('data: [DONE]\n\n')
})
await new Promise(r=>provider.listen(0,'127.0.0.1',r))
fs.writeFileSync(path.join(ctx.root,'config/opencode/opencode.json'),JSON.stringify({provider:{replay:{npm:'@ai-sdk/openai-compatible',options:{baseURL:'http://127.0.0.1:'+provider.address().port+'/v1'},models:{'local-model':{},text:{tools:false}}}}}))
let s
const boot=async opts=>{s=await service(exe,ctx,opts)}
const create=async (agent,model='local-model')=>(await s.call('/api/session','POST',{agent,location:{directory:d},model:{id:model,providerID:'replay'}})).data.id
const url=sid=>'/api/session/'+sid
async function launch(agent,text,model,existing){
  const sid=existing??await create(agent,model)
  const base=url(sid)+'/agent-runs'
  const data={requestID:'start',text}
  const {id}=await s.call(base+loc,'POST',data)
  const api=base+'/'+id
  const get=async()=>(await s.call(api+loc)).data
  const pending=async()=>(await s.call(url(sid)+'/permission')).data
  const reply=async(p,decision)=>s.call(url(sid)+'/permission/'+p.id+'/reply','POST',{decision})
  const finish=async(decide=()=> 'once')=>{
    for(let i=0;i<500;i++){
      const state=await get()
      if(state.finished){
        for(let j=0;j<80;j++){
          const messages=(await s.call(url(sid)+'/message')).data
          const msg=messages.find(m=>m.id===id&&!m.provisional)
          if(msg)return {...state,msg}
          await wait(6)
        }
        throw Error('Missing final message')
      }
      if(state.status==='waiting_approval'){
        for(const p of await pending())await reply(p,await decide(p))
      }
      await wait(6)
    }
    throw Error('Timeout '+JSON.stringify(await get()))
  }
  return {sid,id,api,base,data,get,finish,pending,reply}
}
const until=async check=>{for(let i=0;i<320;i++){const r=await check();if(r)return r;await wait(10)}throw Error('timeout '+check)}
const run=async(...args)=>(await launch(...args)).finish()
try{
  fs.writeFileSync(file,'{"dirty":true}')
  fs.writeFileSync(path.join(ctx.root,'outside.txt'),'restricted')
  fs.symlinkSync(ctx.root,path.join(d,'via'),'junction')
  await boot()
  assert.deepEqual((await s.call('/api/agent')).data.map(a=>a.id),['agents','build','plan'])
  await assert.rejects(create('unknown'))
  const a=await launch('plan-team','delegate')
  const answers=[]
  const one=await a.finish(async p=>{
    answers.push(p.action)
    await assert.rejects(a.reply(p,'always'))
    return 'once'
  })
  assert.equal(one.status,'succeeded',JSON.stringify(one))
  assert.equal(one.tasks.length,1)
  assert.equal(one.msg.content[1].state.metadata.sessionID,one.tasks[0].sessionID)
  assert.equal(answers.length,2)
  const child=one.tasks[0].sessionID
  assert(JSON.stringify((await s.call(url(child)+'/message')).data).includes('dirty'))
  await assert.rejects(s.call(url(child)+'/prompt','POST',{text:'child'}))
  assert.equal((await s.call(a.base+loc,'POST',a.data)).id,a.id)
  await assert.rejects(s.call(a.base+loc,'POST',{...a.data,text:'different'}))
  await assert.rejects(s.call(a.api+'?directory=another'))
  const other=await create('team')
  await assert.rejects(s.call(url(other)+'/agent-runs/'+a.id+loc))
  const seq=(await s.call(a.api+'/events'+loc+'&after=2')).data.map(x=>x.seq)
  assert.equal(seq[0],3);assert.equal(seq.at(-1),one.seq)
  console.log('OK Plan -> Explore, one-shot grants, card, child history, replay, project and request boundaries')
  for(const [role,goal] of [['plan-team','plan-write'],['team','cycle'],['team','blocked'],['team','nested'],['explore','outside'],['explore','link'],['explore','repeat'],['team','many']]){
    const r=await run(role,goal)
    assert(['partial','failed'].includes(r.status),goal+' '+JSON.stringify(r))
    if(goal==='many')assert.equal(r.tasks.length,3)
    assert(!JSON.stringify(r.msg).includes('restricted'))
  }
  assert.equal(fs.readFileSync(file,'utf8'),'{"dirty":true}')
  console.log('OK Plan denial, cycle, shell, recursion, containment, reparse point, duplicate action, team limit')
  // Unsupported commands cannot reach a process executor, including via check.
  for(const goal of ['environment','network','mcp','external','blocked']){
    const subject=await launch('auto',goal)
    let approvals=0
    const denied=await subject.finish(()=>{approvals++;return 'once'})
    assert.equal(denied.status,'partial')
    if(goal==='external'){
      assert.equal(approvals,1)
      assert.equal(denied.actions[0].status,'failed')
      assert.equal(denied.checks.length,0)
    }else assert.equal(approvals,0)
    assert.equal(fs.readFileSync(file,'utf8'),'{"dirty":true}')
  }
  console.log('OK team denies environment files, network calls, MCP, shell and external commands disguised as checks')
  const patch=await launch('auto','patch')
  const result=await patch.finish(p=>{
    assert.equal(fs.readFileSync(file,'utf8'),'{"dirty":true}')
    if(p.action==='bloodcode.patch')assert(p.resources.some(x=>x.includes('ready')))
    return 'once'
  })
  assert.equal(result.status,'succeeded',JSON.stringify(result))
  assert.equal(result.tasks.length,3)
  assert.equal(result.review.revision,result.applied)
  assert.equal(result.checks[0].passed,true)
  assert.equal(result.checks[0].revision,result.applied)
  assert.equal(result.artifact.status,'applied')
  assert.equal(fs.readFileSync(file,'utf8'),'{"ready":true}')
  assert.equal((await s.call(patch.api+'/patch'+loc)).data['demo.json'].base,'{"dirty":true}')
  fs.writeFileSync(file,'dirty again')
  const reject=await (await launch('implement','deny')).finish(p=>p.action==='bloodcode.patch'?'reject':'once')
  assert.equal(reject.artifact.status,'declined')
  assert.equal(fs.readFileSync(file,'utf8'),'dirty again')
  const conflict=await (await launch('implement','write')).finish(p=>{
    if(p.action==='bloodcode.patch')fs.writeFileSync(file,'user edit')
    return 'once'
  })
  assert.equal(conflict.status,'failed')
  assert.equal(fs.readFileSync(file,'utf8'),'user edit')
  console.log('OK staged patch -> independent review -> JSON check -> apply, denial and user edit conflict')
  assert.equal((await run('team','valid','text')).msg.content[0].text,'structured OK')
  const invalid=await run('team','invalid','text')
  assert.equal(invalid.steps,2);assert.equal(invalid.status,'partial');assert.equal(invalid.actions.length,0)
  const reserved=await run('auto','reserve')
  assert.equal(reserved.steps,2)
  assert.equal(reserved.tasks[0].status,'failed')
  assert.equal(reserved.msg.content[0].text,'OK replay')
  assert.equal(reserved.status,'partial')
  console.log('OK child stopped before using reserved budget, final answer preserved')
  const expensive=await run('team','overspend')
  assert.equal(expensive.status,'failed')
  assert.equal(expensive.tasks.length,0)
  const cancel=await launch('auto','timeout')
  const task=await until(async()=>(await cancel.get()).tasks[0])
  const snapshot=(await s.call(url(cancel.sid)+'/message')).data.find(x=>x.id===cancel.id)
  assert.equal(snapshot.content[1].state.metadata.sessionID,task.sessionID)
  assert.equal(snapshot.content[1].state.status,'running')
  await s.call(cancel.api+'/tasks/'+task.sessionID+'/cancel'+loc,'POST',{})
  const end=await cancel.finish()
  assert.equal(end.tasks[0].status,'cancelled')
  const stop=await launch('team','delegate')
  const late=await until(async()=>(await stop.pending())[0])
  await s.call(stop.api+'/cancel'+loc,'POST',{})
  await s.call(stop.api+'/cancel'+loc,'POST',{})
  assert.equal((await stop.finish()).status,'cancelled')
  await assert.rejects(stop.reply(late,'once'))
  console.log('OK text adapter and invalid input, branch stop, tree stop, expired approval')
  function workers(){
    const script="Get-CimInstance -ClassName Win32_Process -Filter 'ParentProcessId = "+s.pid+"' | ForEach-Object { [pscustomobject]@{pid=$_.ProcessId;kind=$_.CommandLine.Split(' ')[-1];rss=$_.WorkingSetSize;peak=$_.PeakWorkingSetSize;parent=$_.ParentProcessId} } | ConvertTo-Json -Compress"
    const data=execFileSync("powershell.exe",['-NoProfile','-Command',script],{encoding:'utf8',windowsHide:true})
    return data.trim()?[JSON.parse(data)].flat():[]
  }
  if(!process.env.SKIP_PROCESS_CHECK){
    for(const kind of ['tools','model']){
      await run('auto','delegate')
      const targets=workers().filter(v=>v.kind===kind&&v.parent===s.pid)
      assert.equal(targets.length,1)
      process.kill(targets[0].pid)
      await wait(100)
      assert.equal((await run('auto','delegate')).status,'succeeded')
    }
    const procs=workers()
    assert.equal(procs.length,2)
    fs.writeFileSync(path.join(root,'services.json'),JSON.stringify(procs.map(({kind,rss,peak})=>({kind,rss,peak}))))
    console.log('OK worker replacement, live snapshot, token limit')
  }
  const resume=await launch('auto','retry-fail')
  await until(async()=>(await resume.get()).tasks[0])
  await s.close()
  // Simulate a power cut after the first of two writes. No automatic replay.
  const staged = new DatabaseSync(path.join(ctx.root,'data/opencode/opencode.db'))
  const data={'demo.json':{path:'demo.json',base:'before',next:'user edit'},'other.json':{path:'other.json',base:null,next:'new'}}
  staged.prepare("UPDATE agent_patch SET status='applying',written=1,data=? WHERE run=?").run(JSON.stringify(data),conflict.id)
  staged.prepare("UPDATE agent_patch SET expires=1 WHERE run=?").run(reject.id)
  staged.close()
  await boot()
  assert.equal((await s.call(url(conflict.sessionID)+'/agent-runs/'+conflict.id+loc)).data.artifact.status,'conflict')
  assert(!fs.existsSync(path.join(d,'other.json')))
  assert.equal(fs.readFileSync(file,'utf8'),'user edit')
  await assert.rejects(s.call(url(reject.sessionID)+'/agent-runs/'+reject.id+'/patch'+loc))
  console.log('OK interrupted multi-file apply reconciliation, expiry')
  assert.equal((await resume.get()).status,'interrupted')
  const retry=await s.call(resume.api+'/retry'+loc,'POST',{})
  assert.notEqual(retry.id,resume.id)
  await until(async()=> (await s.call(resume.base+'/'+retry.id+loc)).data.finished)
  await s.call(url(patch.sid),'DELETE')
  await assert.rejects(s.call(patch.api+'/patch'+loc))
  await s.close()
  await boot({BLOODCODE_AGENTS:'0'})
  assert.deepEqual((await s.call('/api/agent')).data.map(a=>a.id),['build','plan'])
  assert.equal((await a.get()).status,'succeeded')
  await assert.rejects(create('team'))
  await s.close()
  const db=new DatabaseSync(path.join(ctx.root,'data/opencode/opencode.db'))
  assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check,'ok')
  const marker='dirty'
  assert(db.prepare("SELECT count(*) AS n FROM session_part WHERE instr(data,?)>0").get(marker).n>0)
  assert.equal(db.prepare("SELECT count(*) AS n FROM agent_event WHERE instr(data,?)>0").get(marker).n,0)
  assert(!fs.readFileSync(path.join(root,'service.log'),'utf8').includes(marker))
  console.log('OK file marker present in chat, absent from team event journal and diagnostic log')
  db.close()
  console.log('OK restart, explicit retry, deletion, flag off, retained history, integrity')
  if(Number(count)){
    const rows=[]
    for(const mode of ['inline','process']){
      await boot({BLOODCODE_TEAM_WORKERS:mode})
      for(let i=-1;i<Number(count);i++)for(const [agent,goal] of [['team','simple'],['auto','delegate'],['auto','patch']]){
        fs.writeFileSync(file,'{"dirty":true}')
        const state=await run(agent,goal)
        assert.equal(state.status,'succeeded')
        if(i>=0)rows.push({mode,goal,i,ms:state.finished-state.started,tokens:state.tokens,steps:state.steps})
      }
      await s.close()
    }
    fs.writeFileSync(path.join(root,'teams.json'),JSON.stringify(rows,null,2))
  }
}finally{
  await s?.close()
  provider.closeAllConnections()
  provider.close()
}
