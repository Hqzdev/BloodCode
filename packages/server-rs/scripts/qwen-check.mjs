// Replay invalid model actions against a private disposable profile, without executing shell commands.
import {profile,service} from './host.mjs'
import fs from 'node:fs'
import path from 'node:path'
import http from 'node:http'
import assert from 'node:assert/strict'
import {setTimeout as delay} from 'node:timers/promises'
const [exe,root]=process.argv.slice(2)
assert(root&&!fs.existsSync(root))
const ctx=await profile(root), dir=path.join(ctx.root,'project')
const file=path.join(dir,'app.ts')
const code='const name = "old";\nconst other = "old";\n'+('x\n'.repeat(120))
fs.writeFileSync(file,code)
let actions=[],wire=[],step=0,s
const server=http.createServer(async(req,res)=>{
 let raw=''; for await(const piece of req)raw+=piece
 if(!req.url.endsWith('/chat/completions')){res.writeHead(404);res.end();return}
 const body=JSON.parse(raw)
 wire.push(body)
 const n=step++,action=actions[n]
 res.writeHead(200,{'Content-Type':'text/event-stream'})
 const send=(delta,finish_reason=null)=>res.write('data: '+JSON.stringify({id:'chatcmpl-test',model:body.model,object:'chat.completion.chunk',created:1700000000,choices:[{index:0,delta,finish_reason}]})+'\n\n')
 send({role:'assistant',content:''})
 if(action)send({tool_calls:[{index:0,id:'call_'+n,type:'function',function:{name:action[0],arguments:JSON.stringify(action[1])}}]})
 else send({content:'Recorded'})
 send({},action?'tool_calls':'stop');res.end('data: [DONE]\n\n')
})
await new Promise(r=>server.listen(0,'127.0.0.1',r))
fs.writeFileSync(path.join(ctx.root,'config/opencode/opencode.json'),JSON.stringify({provider:{local:{npm:'@ai-sdk/openai-compatible',options:{baseURL:'http://127.0.0.1:'+server.address().port+'/v1'},models:{'qwen-test':{limit:{context:16384}}}}}}))
const read=['read',{path:'app.ts'}],edit=['edit',{path:'app.ts',oldText:'const name = "old";',newText:'const name = "new";'}]
async function run(list,agent='build',text='Inspect app.ts',decide=()=> 'once',variant,pcAccess,permissions){
 actions=list;wire=[];step=0
 const sid=(await s.call('/api/session','POST',{agent,permissions,model:{providerID:'local',id:'qwen-test',variant},location:{directory:dir}})).data.id,url='/api/session/'+sid
 await s.call(url+'/prompt','POST',{text,pcAccess})
 const asked=[]
 for(let loop=0;loop<500;loop++){
  for(const p of (await s.call(url+'/permission')).data){
    asked.push(p.action);if(p.action==='shell')assert.equal(pcAccess,'auto')
    await s.call(url+'/permission/'+p.id+'/reply','POST',{decision:decide(p)})
  }
  const msg=(await s.call(url+'/message?order=desc&limit=2')).data.find(m=>m.type==='assistant'&&m.time.completed)
  if(msg){
    assert(!msg.error,JSON.stringify(msg.error))
    return {msg,url,asked,text:msg.content[0].text,steps:msg.content.slice(1).map(p=>p.state),tools:wire[0].tools?.map(d=>d.function.name)??[]}
  }
  await delay(15)
 }
 throw Error('Replay timeout')
}
try{
 s=await service(exe,ctx)
 const ids=(await s.call('/api/agent')).data.map(p=>p.id)
 assert.deepEqual(ids,['agents','build','plan'])
 const levels=['light','medium','high','very-high','ultra']
 const model=(await s.call('/api/model')).data.find(m=>m.id==='qwen-test')
 assert.deepEqual(model.variants.map(v=>v.id),levels)
 assert.equal(model.experimental.defaultVariant,'medium')
 for(const [i,variant] of levels.entries()){
   const {msg,url}=await run([],null,'Привет',undefined,variant)
   assert.equal(msg.agent,'agents')
   assert.equal(msg.model.variant,variant)
   assert.equal(wire.length,1)
   assert.equal(wire[0].chat_template_kwargs.enable_thinking,i>=2)
   assert.equal(wire[0].max_completion_tokens ?? wire[0].max_tokens,[1024,2048,3072,3584,4096][i])
   const ref={providerID:'local',id:'qwen-test'}
   await assert.rejects(s.call(url+'/model','POST',{model:{...ref,variant:'unknown'}}))
   assert.equal((await s.call(url)).data.model.variant,variant)
   await s.call(url+'/model','POST',{model:{...ref,variant:levels[(i+1)%5]}})
   assert.equal((await s.call(url)).data.model.variant,levels[(i+1)%5])
 }
 const current=await run([],null,'Привет')
 assert.equal(current.msg.model.variant,'medium')
 const session=current.url
 const modelRef={providerID:'local',id:'qwen-test',variant:'very-high'}
 await s.call(session+'/model','POST',{model:modelRef})
 for(const agent of ['build','plan','agents']){
   await s.call(session+'/agent','POST',{agent})
   const state=(await s.call(session)).data
   assert.equal(state.agent,agent)
   assert.equal(state.model.variant,'very-high')
   const previous=new Set((await s.call(session+'/message')).data.map(m=>m.id))
   wire=[]
   await s.call(session+'/prompt','POST',{text:'Привет'})
   let answer
   for(let i=0;i<250&&!answer;i++){
     await delay(15)
     answer=(await s.call(session+'/message')).data.find(m=>!previous.has(m.id)&&m.type==='assistant'&&m.time.completed)
   }
   assert.equal(answer?.agent,agent)
   assert.equal(answer.model.variant,'very-high')
   assert.equal(wire[0].chat_template_kwargs.enable_thinking,true)
   assert.equal(wire[0].max_completion_tokens ?? wire[0].max_tokens,3584)
 }
 console.log('OK same session AGENTS -> Build -> Plan -> AGENTS with Very High')
 console.log('OK AGENTS, all five levels, default, validation and session changes')
 for(const [agent,task,thinking] of [['build-fast','Explain architecture',false],['build-deep','Hi',true],['build','Сколько будет 2+2?',false],['build','Найди причину deadlock',true]]){
  const {tools}=await run([],agent,task)
  assert.equal(wire[0].chat_template_kwargs.enable_thinking,thinking)
  const sys=wire[0].messages.find(m=>m.role==='system').content
  assert.match(sys,/1-3 plain sentences/)
  if(task.includes('2+2')||task==='Hi'){
   assert(!tools.length)
   assert(!sys.includes('Markdown bullets'))
   assert(sys.length<240)
  }else{
   assert.match(sys,/2-5 Markdown bullets/)
   assert.match(sys,/at most one useful status icon/)
   assert.match(sys,/checks actually run/)
   assert.match(sys,/raw JSON/)
  }
 }
 console.log('OK modes, direct question and thinking flags')
 await assert.rejects(s.call(session+'/prompt','POST',{text:'Hi',pcAccess:'unknown'}))
 for(const [access,asked] of [['ask',['read','edit']],['auto',['edit']],['full',[]],[undefined,['read','edit']]]){
   fs.writeFileSync(file,code)
   const r=await run([read,edit],'build','Update the variable',undefined,'high',access)
   assert.deepEqual(r.asked,asked)
   assert.match(fs.readFileSync(file,'utf8'),/const name = "new"/)
 }
 fs.writeFileSync(file,code)
 const protectedPlan=await run([edit],'plan','Change the variable',undefined,'ultra','full')
 assert(!protectedPlan.tools.includes('edit')&&!protectedPlan.tools.includes('shell'))
 assert.equal(fs.readFileSync(file,'utf8'),code)
 assert.deepEqual((await run([['read',{path:'.env'}]],'build','Inspect the project',()=> 'reject','light','auto')).asked,['read'])
 const block=await run([read,edit],'build','Update the variable',undefined,'medium','full',[{action:'edit',resource:'*',effect:'deny'}])
 assert.match(block.text,/запрещён/)
 assert.equal(fs.readFileSync(file,'utf8'),code)
 const cmd=await run([['shell',{command:'Write-Output 42'}]],'build','Run a command',()=> 'reject','light','auto')
 assert.deepEqual(cmd.asked,['shell'])
 assert.match(cmd.text,/запрещён/)
 console.log('OK explicit session denial overrides full access, auto requires shell approval')
 console.log('OK PC access, unknown level rejected, sensitive file prompt, Plan stays read-only')
 const plan=await run([edit,['shell',{command:'echo blocked'}]],'plan','Change app.ts')
 assert(!plan.tools.includes('edit')&&!plan.tools.includes('shell')&&!plan.asked.length)
 for(const req of wire){
  const sys=req.messages.find(m=>m.role==='system').content
  assert.match(sys,/numbered steps/)
  assert.equal(sys.split('2-5 Markdown bullets').length,2)
  assert(!sys.includes('After edits'))
 }
 console.log('OK concise replies, Markdown, emoji limit and Plan instructions')
 await run([],'build-fast','Сравни массив и множество')
 assert.match(wire[0].messages.find(m=>m.role==='system').content,/таблицу Markdown/)
 const schema=await run([['read',{path:'app.ts',bogus:true}],['read',{path:'app.ts',start:2,count:1}]])
 assert.deepEqual(schema.asked,['read'])
 assert.match(schema.steps[1].content[0].text,/next_line.*3/)
 assert(!schema.steps[1].content[0].text.includes('const name'))
 console.log('OK Plan isolation, schema repair, read range and continuation')
 fs.writeFileSync(file,'const feeRate2 = 1;\n'+'// skip\n'.repeat(200)+'const feeRate20 = 9;\n')
 const focused=await run([read,['read',{path:'app.ts',start:1,count:3}]],'plan','Find feeRate20 in app.ts')
 const result=JSON.parse(focused.steps[0].content[0].text)
 assert.equal(result.next_line,9)
 assert.deepEqual(result.exact_matches_for_requested_identifiers,[{identifier:'feeRate20',line:202,code:'const feeRate20 = 9;'}])
 assert(!focused.steps[1].content[0].text.includes('feeRate20'))
 fs.writeFileSync(file,code)
 console.log('OK exact identifier, misleading prefix and explicit range')
 const repeat=await run([['read',{path:'missing'}],['read',{path:'missing'}],['read',{path:'missing'}]])
 assert.equal(repeat.asked.length,2)
 const deny=await run([read,edit,['write',{path:'app.ts',content:'forbidden'}]],'build','Change name',p=>p.action==='edit'?'reject':'once')
 assert.equal(wire.length,2);assert.match(deny.text,/запрещён/);assert.equal(fs.readFileSync(file,'utf8'),code)
 const changed=await run([read,edit],'build','Change name',p=>{if(p.action==='edit')fs.writeFileSync(file,'user edit');return 'once'})
 assert.equal(changed.steps[1].status,'error');assert.equal(fs.readFileSync(file,'utf8'),'user edit');fs.writeFileSync(file,code)
 console.log('OK repeat blocked, permission denial, concurrent edit preserved')
 const match=await run([read,['edit',{path:'app.ts',oldText:'old',newText:'new'}],read,edit])
 assert.match(match.steps[1].error.message,/line/);assert.match(match.text,/сверена/);assert.equal(fs.readFileSync(file,'utf8'),code.replace('old','new'))
 const find=await run([['find_symbol',{query:'name'}],['search_code',{query:'other'}],['find_file',{query:'app.ts'}]])
 for(const part of find.steps)assert.match(part.content[0].text,/app\.ts/)
 const discovery=await run([['search_tools',{query:'get_errors'}]])
 assert(!discovery.tools.includes('get_errors'));assert(wire[1].tools.some(d=>d.function.name==='get_errors'))
 console.log('OK ambiguous edit, disk verification, file/symbol/code search, lazy tool discovery')
}finally{await s?.close(); server.closeAllConnections();server.close()}
