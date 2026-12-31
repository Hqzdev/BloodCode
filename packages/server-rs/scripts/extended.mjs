// Node 24. Local, isolated profile and loopback fixtures. No provider account needed.
import assert from 'node:assert/strict'
import {once} from 'node:events'
import {setTimeout as sleep} from 'node:timers/promises'
import crypto from 'node:crypto'
import fs from 'node:fs'
import http from 'node:http'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
import {profile,service} from './host.mjs'
import {create,replay,turn,ref} from './replay.mjs'
const [exe,root]=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Use a new directory')
const ctx=await profile(root),fixture=await replay(),dir=path.join(ctx.root,'project')
const post='POST',put='PUT',del='DELETE',patch='PATCH',get='GET'
const X='/api/experimental/', cfg=path.join(ctx.root,'config/opencode')
const trace=(route)=>{if(process.env.NATIVE_COVERAGE)fs.appendFileSync(process.env.NATIVE_COVERAGE,'GET '+route+'\n')}
const provider=http.createServer(async(req,res)=>{
  const parts=[]
  for await(const b of req)parts.push(b)
  const input=Buffer.concat(parts).toString()
  const respond=x=>{res.setHeader('content-type','application/json');res.end(JSON.stringify(x))}
  switch(req.url.split('?')[0]){
    case '/token':{
      let form=new URLSearchParams(input)
      assert.equal(form.get('code'),'test');assert.equal(form.get('code_verifier').length,64)
      return respond({access_token:'fake-local-only'})
    }
    case '/.well-known/opencode':return respond({env:'NATIVE_TEST_CREDENTIAL'})
    case '/images/generations':return respond({data:[{b64_json:'AQID'}]})
    case '/audio/speech':res.setHeader('Content-Type','audio/mpeg');return res.end('audio fixture')
    case '/audio/transcriptions':assert(input.includes('audio fixture'));return respond({text:'speech'})
    case '/videos':return respond({id:'mock1'})
    case '/videos/mock1':return respond({status:'completed'})
    case '/videos/mock1/content':res.setHeader('Content-Type','video/mp4');return res.end('video fixture')
    case '/voice':return respond({transport:{type:'webrtc',sdp:'answer'}})
    case '/search':return respond({results:[{title:'First',url:'https://example.invalid',content:'demo'}]})
    case '/usage':return respond({limits:[]})
    case '/execute':return respond({output:'called'})
    case '/mcp':{
      const {id,method}=JSON.parse(input)
      const result={
        initialize:{protocolVersion:'2025-06-18',capabilities:{}},
        'tools/list':{tools:[{name:'echo',inputSchema:{type:'object'}}]},
        'resources/list':{resources:[{name:'doc',uri:'ui://doc'}]},
        'resources/templates/list':{resourceTemplates:[]},
        'resources/read':{contents:[{uri:'ui://doc',text:'hello'}]},
        'tools/call':{content:[{type:'text',text:'echo'}]},
      }[method]
      return respond({id,jsonrpc:'2.0',result})
    }
    default:res.statusCode=404;res.end()
  }
})
provider.listen(0,'127.0.0.1');await once(provider,'listening')
const base='http://127.0.0.1:'+provider.address().port
fixture.setup(ctx)
const config=path.join(cfg,'opencode.json')
const settings=JSON.parse(fs.readFileSync(config))
ctx.env.NATIVE_TEST_CREDENTIAL='dummy'
settings.native={integrations:{openai:{
  test:{type:'oauth',authorizationURL:base+'/auth',tokenURL:base+'/token',clientID:'test',redirectURI:base+'/done'},
  external:{type:'external',env:'NATIVE_TEST_CREDENTIAL'},
  helper:{type:'command',command:[process.execPath,'-e','console.log("dummy")']}
}},voice:{models:[],sessionURL:base+'/voice'},media:{replay:{baseURL:base}},search:{demo:{url:base+'/search'}},usageURL:base+'/usage'}
fs.writeFileSync(config,JSON.stringify(settings))
for(const [k,v] of Object.entries({
  'plugins/demo/manifest.json':JSON.stringify({id:'demo',gui:'bundle.js',rpc:{ping:base+'/execute'}}),
  'plugins/demo/bundle.js':'export default 42',
  'commands/demo.md':'Test $ARGUMENTS',
  'skills/demo/SKILL.md':'---\nname: demo\ndescription: Test\n---\nTest skill'
})){
  fs.mkdirSync(path.dirname(path.join(cfg,k)),{recursive:true});fs.writeFileSync(path.join(cfg,k),v)
}
const git=(...args)=>execFileSync('git',args,{cwd:dir,windowsHide:true,stdio:'pipe'})
git('init','--quiet');git('-c','user.email=local@example.invalid','-c','user.name=Test','commit','--allow-empty','-m','empty')
const wait=async fn=>{for(let i=0;i<180;i++){const x=await fn();if(x)return x;await sleep(35)}throw Error('Timed out '+fn)}
let s
try{
  s=await service(exe,ctx)
  const call=(...args)=>s.call(...args),raw=(...args)=>s.raw(...args)
  const sid=await create(s,dir),prefix='/api/session/'+sid,e=X+'session/'+sid
  const pair=await call('/api/pair',post),link='/auth/connect/'+pair.code
  const {token}=await call(link,get,null,{headers:{}})
  assert.equal((await raw(link,get,null,{headers:{}})).status,401)
  assert.equal((await raw('/api/info',get,null,{headers:{authorization:'Basic '+Buffer.from('opencode:'+token).toString('base64')}})).status,200)
  console.log('OK one-time pairing, exchanged credential')
  await turn(s,sid)
  for(const category of ['agent','provider','integration']){
    const p='/api/'+category,list=(await call(p)).data
    assert(list.length)
    assert.equal((await call(p+'/'+list[0].id)).data.id,list[0].id)
  }
  for(const path of ['session/active','model/default','project','fs/list','shell','vcs','vcs/base','vcs/branch','config','config/shell','pty'])await call('/api/'+path)
  const first=(await call(prefix+'/message')).data[0]
  assert.equal((await call(prefix+'/message/'+first.id)).data.id,first.id)
  await call(prefix+'/agent',post,{agent:'build'})
  await call(prefix+'/model',post,{model:ref})
  await call(prefix+'/view',post,{idle:Date.now()})
  const dest=path.join(dir,'nested');fs.mkdirSync(dest)
  for(const directory of [dest,dir])await call(prefix+'/move',post,{directory})
  await call('/api/project/'+(await call(prefix)).data.projectID,patch,{name:'Local fixture'})
  await call('/api/vcs/init?directory='+encodeURIComponent(dest),post)
  const pty=(await call('/api/pty',post,{command:'cmd.exe',args:['/d','/q']})).data
  await call('/api/pty/'+pty.id);await call('/api/pty/'+pty.id,del)
  assert.equal((await call(X+'generate/text',post,{model:ref,prompt:'test'})).data.text,'OK replay')
  await call('/api/integration/openai/connect/key',post,{key:'temporary-fixture'})
  for(const c of (await call('/api/credential')).data)await call('/api/credential/'+c.id,del)
  console.log('OK catalog detail, selectors, message lookup, project update, nested Git, local key and PTY')
  const log=(await (await raw(e+'/log?after=0')).text()).trim().split('\n\n').map(s=>JSON.parse(s.slice(5)))
  assert.equal(log.at(-1).type,'log.synced')
  assert(log.length>1&&log[0].durable.seq>0)
  await call('/api/location')
  assert((await call('/api/debug/location')).length>0)
  await call('/api/debug/location',del)
  const mem=await call('/api/debug/heap-dump',post)
  assert(mem.memory.rss>0&&fs.existsSync(mem.path))
  console.log('OK replay boundary and native process counters')
  const ins=e+'/instructions/entries'
  await call(ins+'/test',put,{value:{content:'Use tidy code'}})
  assert.equal((await call(ins)).data[0].key,'test')
  await call(ins+'/test',del)
  await call(prefix+'/environment',put,{variables:{SAMPLE:'1'}})
  const form=prefix+'/form',fields={title:'Question',fields:[]}
  const f=form+'/'+(await call(form,post,fields)).data.id
  await call('/api/form');await call(form);await call(f);await call(f+'/reply',post,{answer:{}})
  const f2=form+'/'+(await call(form,post,fields)).data.id
  await call(f2,del)
  for(const p of [e+'/context/usage',e+'/context/raw',X+'session/stats',prefix+'/diff',prefix+'/inbox','/api/permission/saved'])await call(p)
  const side=(await call(e+'/side',post,{question:'Second opinion'})).data
  await call(e+'/side');await call(X+'session/'+side.id+'/side/metadata')
  await call(X+'session/'+side.id+'/wait',post)
  const message=(await call(prefix+'/message')).data.find(x=>x.type==='user')
  const rev=prefix+'/revert'
  await call(rev+'/stage',post,{messageID:message.id});await call(rev,del)
  await call(rev+'/stage',post,{messageID:message.id});await call(rev+'/commit',post)
  console.log('OK instructions, forms, context, side session, revert stage/clear/commit')
  const blob=X+'blob'
  const saved=(await call(blob+'?sessionID='+sid+'&name=demo.txt',post,null,{body:Buffer.from('demo')})).data
  const bp=blob+'/'+saved.id
  assert.equal((await (await raw(bp+'/content')).text()),'demo')
  assert.equal(await (await raw(X+'media/'+crypto.createHash('sha256').update('demo').digest('hex'))).text(),'demo')
  await call(bp,patch,{name:'changed.txt'});assert.equal((await call(bp)).data.name,'changed.txt')
  await call(e+'/asset');await call(blob);await call(bp,del)
  const art=X+'artifacts'
  await call(art+'/providers')
  const files={'index.html':'<p>demo</p>'}
  const ap=art+'/'+(await call(art,post,{files,title:'Example',sessionID:sid})).data.id
  await call(art);await call(ap);await call(ap,patch,{files,title:'Revised'})
  assert.equal(await (await raw(ap+'/view/index.html')).text(),files['index.html'])
  await call(ap,del)
  const space=(k,v)=>call(X+'space/'+k,post,v)
  const {spaces}=await space('write',{changes:[{space:'tests',key:'answer',value:'42'}]})
  const page=(await space('sync',{spaces:[{space:'tests'}]})).pages[0]
  assert.equal(page.entries[0].value,'42')
  await space('subscribe',{stream:'local',spaces});await space('unsubscribe',{stream:'local',spaces:['tests']});await space('reset',{})
  console.log('OK binary data, digest, artifacts and space revisions')

  for(const name of ['plugin','plugin/gui?id=demo','reference','command','skill','websearch/provider'])await call('/api/'+name)
  await call('/api/plugin/check',post,{})
  await call('/api/plugin/update',post,{targets:[]})
  assert.equal((await call('/api/rpc/demo/ping',post,{input:{}})).output,'called')
  assert.equal(await (await raw(X+'plugin/demo/gui/bundle')).text(),'export default 42')
  const skill=(await call('/api/skill')).data[0]
  assert((await (await raw(X+'skill/'+skill.id+'/file/SKILL.md')).text()).includes('Test skill'))
  await call('/api/websearch',post,{query:'test'})
  await call('/api/location/reload',post)
  await call(X+'config',patch,{experimental:{mcp_apps:true}})
  for(const n of ['flag','migration/v1','usage/limits','job'])await call(X+n)
  console.log('OK command and skill catalogs, local plugin, RPC, search and config')
  await call(prefix+'/command',post,{name:'demo',text:'test'})
  await call(e+'/wait',post)
  await call(e+'/skill',post,{id:skill.id})
  await call(prefix+'/compact',post,{})
  await call(e+'/wait',post)
  const work='/api/worktree',projectID=(await call(prefix)).data.projectID
  const tree=(await call(work,post,{projectID,name:'extra'})).directory
  await call(work+'/refresh',post,{projectID})
  await call(work+'?projectID='+projectID)
  await call(work,del,{projectID,directory:tree,force:false})
  const perm=prefix+'/permission',answer=call(perm,post,{action:'read',resources:['demo.txt']})
  const pending=await wait(async()=>(await call(perm)).data[0])
  await call('/api/permission/request');await call(perm+'/'+pending.id)
  await call(perm+'/'+pending.id+'/reply',post,{decision:'always'})
  assert.equal((await answer).data.effect,'allow')
  const entry=(await call('/api/permission/saved')).data[0]
  assert.equal((await call(perm,post,{action:'read',resources:['demo.txt']})).data.effect,'allow')
  await call('/api/permission/saved/'+entry.id,patch,{action:'read',resource:'test.txt'})
  await call('/api/permission/saved/'+entry.id,del)
  const busy=await create(s,dir,'Queue'),b='/api/session/'+busy
  await call(b+'/prompt',post,{text:'pause-for-cancel'})
  await call(b+'/background',post,{})
  await call(b+'/prompt',post,{text:'queued',delivery:'queue'})
  const item=(await call(b+'/inbox')).data[0]
  await call(b+'/inbox/'+item.id,patch,{delivery:'steer'})
  await call(b+'/inbox/'+item.id,del)
  assert.equal((await call(b+'/inbox')).data.length,0)
  await call(b+'/interrupt',post);await call(X+'session/'+busy+'/wait',post)
  await call(b+'/shell',post,{command:'Start-Sleep -Seconds 10'})
  const job=(await call(X+'job?sessionID='+busy)).data[0]
  await call(X+'job/'+job.id+'/cancel',post)
  console.log('OK command and skill execution, compaction, Git worktree, saved approval, queue and cancellation')
  const speech=X+'generate/',payload={model:ref,prompt:'test'}
  assert.equal((await call(speech+'image',post,payload)).data.images[0].data,'AQID')
  const audio=await (await raw(speech+'speech',post,{model:ref,text:'test'})).text()
  const transcript=await call(speech+'transcription',post,{model:ref,audio:{mime:'audio/mpeg',data:Buffer.from(audio).toString('base64')}})
  assert.equal(transcript.data.text,'speech')
  const vid=(await call(speech+'video',post,payload)).data.id
  assert.equal((await call(speech+'video/'+vid)).data.status,'completed')
  await call(X+'voice/models')
  assert.equal((await call(X+'voice/session',post,{model:'fixture',transport:{type:'webrtc',sdp:'offer'}})).data.transport.sdp,'answer')
  await call(X+'generate',post,payload)
  const answers=await call(speech+'decisions',post,{model:ref,input:[{type:'text',text:'ok'}],questions:[{type:'predicate',id:'check',question:'True?'}]})
  assert.equal(answers.data.answers[0].value,true)
  console.log('OK local image, audio, transcription, video and voice fixtures')
  const mc=X+'mcp/fixture'
  await call(mc,put,{config:{type:'remote',url:base+'/mcp',disabled:true}})
  await call(mc+'/connect',post)
  await wait(async()=>(await call('/api/mcp')).data.some(x=>x.name==='fixture'))
  assert.equal((await call('/api/mcp/resource')).data.resources[0].name,'doc')
  const result=await call(mc+'/app/resource',post,{sessionID:sid,uri:'ui://doc'})
  assert.equal(result.data.contents[0].text,'hello')
  assert.equal((await call(mc+'/app/call',post,{sessionID:sid,name:'echo'})).data.content[0].text,'echo')
  await call(mc+'/disconnect',post);await call(mc,del)
  const push=X+'push',dev=push+'/device/device1'
  const keys=crypto.createECDH('prime256v1');keys.generateKeys()
  const registration=await call(dev,put,{name:'Test',platform:'ios',publicKey:keys.getPublicKey('base64'),callbackURL:'https://example.invalid/',expiresAt:Date.now()+60000})
  assert.equal(keys.computeSecret(registration.data.publicKey,'base64').length,32)
  await call(dev,patch,{paused:true});await call(push+'/settings',put,{paused:true})
  for(const url of [dev,push]){await call(url+'/session/'+sid,put,{level:'attention'});await call(url+'/session/'+sid,del)}
  assert.equal((await call(push)).data.devices.length,1);await call(dev,del)
  console.log('OK remote MCP catalog/app calls, device registration and preferences')
  const conn='/api/integration/openai/connect/'
  await call(X+'integration/wellknown',post,{url:base})
  await call(conn+'external',post,{methodID:'external'})
  const oa=(await call(conn+'oauth',post,{methodID:'test'})).data
  assert.equal(new URL(oa.url).searchParams.get('code_challenge_method'),'S256')
  const oauth=conn+'oauth/'+oa.attemptID
  assert.equal((await call(oauth)).data.status,'pending')
  await call(oauth+'/complete',post,{code:'test'})
  assert.equal((await call(oauth)).data.status,'complete')
  await call(oauth,del)
  const command=conn+'command/'+(await call(conn+'command',post,{methodID:'helper'})).data.attemptID
  await wait(async()=>(await call(command)).data.status==='complete')
  await call(command,del)
  const credentials=(await call('/api/credential')).data;assert.equal(credentials.length,3)
  for(const {id} of credentials)await call('/api/credential/'+id,del)
  console.log('OK OAuth code plus PKCE, helper, external credential and removal')
  const reg=JSON.parse(fs.readFileSync(ctx.registration))
  const machine=X+'machine'
  assert((await call(machine,post,{name:'worker',reach:[]})).data.join.startsWith('ocjoin_'))
  assert.equal((await call(machine)).data[0].status.type,'unpaired')
  await call(machine+'/worker',del)
  const tty=e+'/terminal'
  const created=(await call(tty,post,{title:'Demo',command:'powershell.exe',args:['-NoProfile','-NoLogo'],env:{}})).data
  const term=X+'persistent-pty/'+created.id
  await call(tty);await call(tty+'/read');await call(term)
  await call(term,put,{title:'Renamed',size:{cols:100,rows:30}})
  const ticket=(await call(term+'/connect-token',post)).data.ticket
  const ws=new WebSocket(reg.url.replace('http:','ws:')+term+'/connect?ticket='+ticket)
  await once(ws,'open');trace(term+'/connect');ws.close()
  await call(term+'/snapshot');await call(term,del)
  await call(X+'persistent-pty/handoff',post);await call(X+'persistent-pty/shutdown',post)
  console.log('OK worker invitation and session terminal reconnect, resize and snapshot')
  const auto=X+'automation'
  const a=auto+'/'+(await call(auto,post,{name:'Test',sessionID:sid,trigger:{type:'every',every:'1h'},action:{type:'shell',command:'Write-Output ok'}})).data.id
  await call(a+'/pause',post)
  await call(a,patch,{name:'Schedule'})
  assert.equal((await call(a)).data.status,'paused')
  await call('/api/dispose',post);await wait(async()=>!fs.existsSync(ctx.registration))
  await s.close();s=await service(exe,ctx)
  assert.equal((await call(auto)).data[0].name,'Schedule')
  await call(a+'/resume',post)
  assert.equal((await call(a+'/run',post)).data.lastOutcome,'fired')
  await call(a,patch,{trigger:{type:'at',at:new Date(Date.now()+1250).toISOString()}})
  await wait(async()=>(await call(a)).data.runCount===2)
  await call(a,del)
  console.log('OK automation pause, restart, resume, manual run and timed trigger')
}finally{
  if(s){
    for(const {id} of (await s.call('/api/credential').catch(()=>({data:[]}))).data)await s.call('/api/credential/'+id,del).catch(()=>{})
    await s.call(X+'push/device/device1',del).catch(()=>{})
    await s.call('/api/dispose',post).catch(()=>{})
    await s.close()
  }
  fixture.close();provider.closeAllConnections();provider.close()
}
