// Exercise the real dispatch loop using a loopback-only mock model and disposable files.
import {profile, service} from './host.mjs'
import {setTimeout as delay} from 'node:timers/promises'
import http from 'node:http'
import path from 'node:path'
import fs from 'node:fs'
import assert from 'node:assert/strict'
const [exe,root,variant='qwen']=process.argv.slice(2)
assert(['qwen','generic'].includes(variant))
const generic=variant==='generic', modelID=generic?'example-local':'qwen-test'
assert(root&&!fs.existsSync(root),'A fresh directory is required')
const ctx=await profile(root),dir=path.join(ctx.root,'project')
const files=['one.ts','two.ts','one.test.ts']
let current,wire=[]
const server=http.createServer(async(req,res)=>{
 let raw='';for await(const b of req)raw+=b
 if(!req.url.endsWith('/chat/completions')){res.writeHead(404);res.end();return}
 const body=JSON.parse(raw),messages=body.messages
 const sys=messages.find(m=>m.role==='system')?.content
 const role=String(sys).match(/BloodCode (\w+)/)?.[1]
 wire.push({role,body})
 const n=messages.filter(m=>m.role==='tool').length
 const target=current==='excluded'?'one.test.ts':sys.includes('Scope: two.ts')?'two.ts':'one.ts'
 let call=null
 if(role==='implement'&&n===0)call=['edit',{path:current==='outside'?'two.ts':target,oldText:'old',newText:'new'}]
 if(role!=='implement'&&n===0&&body.tools?.length)call=['read',{path:'one.ts'}]
 if(current==='retry'&&role==='implement'&&body.tool_choice!=='required')call=null
 if(current==='repeat'&&body.tools?.length)call=['read',{path:'one.ts'}]
 if(current==='hostile'&&n===0)call=['write',{path:'one.ts',content:'forbidden'}]
 res.writeHead(200,{'content-type':'text/event-stream'})
 const send=(delta,finish_reason=null)=>res.write('data: '+JSON.stringify({id:'chatcmpl-dispatch',model:body.model,object:'chat.completion.chunk',created:1711000000,choices:[{delta,index:0,finish_reason}]})+'\n\n')
 send({role:'assistant',content:''})
 if(call)send({tool_calls:[{index:0,id:'call_'+n,type:'function',function:{name:call[0],arguments:JSON.stringify(call[1])}}]})
 else send({content:current==='empty'&&role==='review'?'':role+' report'})
 send({},call?'tool_calls':'stop');res.end('data: [DONE]\n\n')
})
await new Promise(r=>server.listen(0,'127.0.0.1',r))
fs.writeFileSync(path.join(ctx.root,'config/opencode/opencode.json'),JSON.stringify({provider:{local:{npm:'@ai-sdk/openai-compatible',options:{baseURL:'http://127.0.0.1:'+server.address().port+'/v1'},models:{[modelID]:generic?{harness:true}:{}}}}}))
let s
async function run(mode,text,kind='normal',variant,pcAccess){
 current=kind;wire=[]
 for(const f of files)fs.writeFileSync(path.join(dir,f),'old\n')
 const sid=(await s.call('/api/session','POST',{agent:mode,model:{id:modelID,providerID:'local',variant},location:{directory:dir}})).data.id
 const url='/api/session/'+sid
 await s.call(url+'/prompt','POST',{text,pcAccess})
 const decisions=[]
 for(let loop=0;loop<650;loop++){
  for(const p of (await s.call(url+'/permission')).data){
   decisions.push(p.action)
   assert(!['shell','write','edit'].includes(p.action))
   if(p.action==='bloodcode.patch')for(const f of files)assert.equal(fs.readFileSync(path.join(dir,f),'utf8'),'old\n')
   const decision=kind==='denied'&&p.action.startsWith('Подготовить')||kind==='decline'&&p.action==='bloodcode.patch'?'reject':'once'
   await s.call(url+'/permission/'+p.id+'/reply','POST',{decision})
  }
  const msg=(await s.call(url+'/message')).data.find(m=>m.type==='assistant'&&!m.provisional&&m.time.completed)
  if(msg){
    const state=(await s.call(url+'/agent-runs/'+msg.id+'?directory='+encodeURIComponent(dir))).data
    const changed=files.filter(f=>fs.readFileSync(path.join(dir,f),'utf8')!=='old\n')
    assert(wire.every(w=>w.role!=='lead'&&!(w.body.tools||[]).some(t=>t.function.name==='subagent')))
    const roles=state.tasks.map(t=>t.role)
    return {state,decisions,roles,changed,answer:msg.content.filter(x=>x.type==='text').map(x=>x.text).join('')}
  }
  await delay(15)
 }
 throw Error('Timeout '+mode)
}
try{
 s=await service(exe,ctx)
 const ids=(await s.call('/api/agent')).data.map(a=>a.id)
 assert.deepEqual(ids,['agents','build','plan'])
 const split='Исправь оба файла one.ts и two.ts.'
 const one='Обнови one.ts. Не меняйте тесты.'
 const a=await run('agents',split,'normal','ultra')
 assert(wire.length>1)
 for(const {body} of wire){
   const cap=body.max_completion_tokens ?? body.max_tokens
   assert(cap>2048 && cap<=4096,String(cap))
   if(generic)assert.equal(body.chat_template_kwargs,undefined)
   else assert.equal(body.chat_template_kwargs.enable_thinking,true)
 }
 assert.deepEqual(a.roles,['implement','implement','review'])
 assert.deepEqual(a.changed,['one.ts','two.ts'])
 assert.equal(a.state.review.revision,a.state.applied)
 assert.equal(a.decisions.filter(d=>d==='bloodcode.patch').length,1)
 assert.equal(a.state.status,'succeeded')
 assert.match(a.answer,/Рецензия получена\. Автоматические проверки не запускались\./)
 assert(!a.answer.includes('0 из 0'))
 for(const {role,body} of wire){
  const sys=body.messages.find(m=>m.role==='system').content
  assert.match(sys,/1-3 short Markdown bullets/)
  assert.match(sys,/no heading, emoji or preamble/)
  assert.match(sys,role==='review'?/Reads already include the staged patch/:/staged draft in 1-2 sentences/)
 }
 assert.match(JSON.stringify(wire.at(-1).body.messages),/two.ts/)
 console.log('OK two scoped implementers, joint review, one final approval')
 const auto=await run('agents',one,'normal','medium','auto')
 assert.deepEqual(auto.decisions,['bloodcode.patch'])
 assert.deepEqual(auto.changed,['one.ts'])
 const full=await run('agents',one,'normal','medium','full')
 assert.deepEqual(full.decisions,[])
 assert.equal(full.state.review.revision,full.state.applied)
 assert.deepEqual(full.changed,['one.ts'])
 const escaped=await run('agents',one,'outside','medium','full')
 assert.deepEqual(escaped.changed,[])
 console.log('OK PC access for agents, patch confirmation and scope restrictions')
 const b=await run('agents',one)
 assert.deepEqual(b.roles,['implement','review'])
 assert.deepEqual(b.changed,['one.ts'])
 const unknown=await run('agents','Исправь найденное значение')
 assert.deepEqual(unknown.roles,['explore','implement','review'])
 assert.deepEqual(unknown.changed,['one.ts'])
 const retry=await run('agents',one,'retry')
 // This fixture ignores the retry unless the provider supports required tool choice.
 // The generic adapter must leave the workspace intact and report a failed edit.
 assert.deepEqual(retry.changed,generic?[]:['one.ts'])
 assert.equal(wire.filter(w=>w.body.tool_choice==='required').length,generic?0:1)
 if(generic){
  assert.notEqual(retry.state.status,'succeeded')
  assert(!retry.decisions.includes('bloodcode.patch'))
  assert.equal(wire.filter(w=>w.role==='implement').length,2)
 }
 const repeated=await run('agents-research','Inspect one.ts','repeat')
 assert.deepEqual(repeated.roles,['explore','review'])
 assert.equal(repeated.decisions.filter(d=>d.startsWith('Чтение')).length,2)
 assert.equal(repeated.state.status,'succeeded')
 console.log('OK one correction on missing patch, no repeated identical research read')
 console.log('OK focused and discovery routes, narrow exclusions')
 for(const [mode,text] of [['agents-review',split],['agents-research',split],['agents','Ничего не меняй. Только план.']]){
  const r=await run(mode,text);assert.deepEqual(r.roles,['explore','review'])
  assert(r.state.readOnly);assert.deepEqual(r.changed,[])
  for(const {role,body} of wire){
   const sys=body.messages.find(m=>m.role==='system').content
   assert.match(sys,role==='review'?/Separate verified facts from gaps/:/finding and its source/)
  }
  assert(!wire.some(w=>(w.body.tools||[]).some(t=>['edit','write'].includes(t.function.name))))
 }
 console.log('OK read-only research, audit and plan')
 for(const [mode,text,kind] of [['agents',split,'outside'],['agents',one,'excluded'],['agents',one,'denied'],['agents',one,'decline'],['agents',one,'empty'],['agents-review',one,'hostile']]){
  const r=await run(mode,text,kind)
  assert.deepEqual(r.changed,[],kind)
  assert(!r.state.applied,kind)
  if(kind!=='decline')assert(!r.decisions.includes('bloodcode.patch'),kind)
 }
 console.log('OK no application on escaped scope, excluded tests, refusal, empty review or forbidden tool')
}finally{await s?.close();server.closeAllConnections();server.close()}
