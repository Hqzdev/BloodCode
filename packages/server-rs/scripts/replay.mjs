import http from 'node:http'
import fs from 'node:fs'
import path from 'node:path'
import {setTimeout as delay} from 'node:timers/promises'
export const ref={providerID:'replay',id:'local-model'}
export async function replay(){
  let count=0
  const server=http.createServer(async(req,res)=>{
    let body=''
    for await(const part of req)body+=part
    if(!req.url.endsWith('/chat/completions')){res.writeHead(404);res.end();return}
    count++
    let data=JSON.parse(body)
    const chunk=(delta,finish_reason=null)=>({id:'chatcmpl-1',object:'chat.completion.chunk',created:1731111111,model:ref.id,choices:[{index:0,delta,finish_reason}],...(finish_reason?{usage:{prompt_tokens:12,completion_tokens:4,total_tokens:16}}:{})})
    if(!data.stream){
      res.writeHead(200,{'Content-Type':'application/json'})
      res.end(JSON.stringify({...chunk({},'stop'),object:'chat.completion',choices:[{index:0,message:{role:'assistant',content:'OK replay'},finish_reason:'stop'}]}));return
    }
    res.writeHead(200,{'Content-Type':'text/event-stream','Cache-Control':'no-cache'})
    const send=c=>res.write('data: '+JSON.stringify(c)+'\n\n')
    send(chunk({role:'assistant',content:''}))
    if(body.includes('pause-for-cancel'))await delay(900)
    if(body.includes('invoke-mcp')&&!data.messages.some(m=>m.role==='tool')){
      send(chunk({tool_calls:[{index:0,id:'call_mcp',type:'function',function:{name:'mcp_sample_echo',arguments:JSON.stringify({text:'MCP round trip'})}}]}))
      send(chunk({},'tool_calls'))
      res.end('data: [DONE]\n\n');return
    }
    if(body.includes('invoke-write')&&!data.messages.some(m=>m.role==='tool')){
      send(chunk({tool_calls:[{index:0,id:'call_1',type:'function',function:{name:'write',arguments:JSON.stringify({path:'approved.txt',content:'accepted'})}}]}))
      send(chunk({},'tool_calls'))
      res.end('data: [DONE]\n\n');return
    }
    if(body.includes('Return only JSON')&&body.includes('answers')){
      send(chunk({content:JSON.stringify({answers:[{type:"predicate",id:"check",value:true}]})}))
      send(chunk({},'stop'));res.end('data: [DONE]\n\n');return
    }
    for(const content of ['OK',' re','play']) send(chunk({content}))
    send(chunk({},'stop'))
    res.end('data: [DONE]\n\n')
  })
  await new Promise(r=>server.listen(0,'127.0.0.1',r))
  const baseURL='http://127.0.0.1:'+server.address().port+'/v1'
  return {count:()=>count,close(){server.closeAllConnections();server.close()},setup(ctx){
    const config={model:'replay/local-model',small_model:'replay/local-model',provider:{replay:{name:'Replay',npm:'@ai-sdk/openai-compatible',options:{baseURL,apiKey:'offline'},models:{'local-model':{name:'Replay',limit:{context:32768,output:4096}}}}}}
    fs.writeFileSync(path.join(ctx.root,'config/opencode/opencode.json'),JSON.stringify(config))
    ctx.env.OPENCODE_DISABLE_SHARE='1'
  }}
}
export async function create(s,d,title='Replay'){
  return (await s.call('/api/session','POST',{title,location:{directory:d},model:ref,agent:'build'})).data.id
}
export async function turn(s,sid,text='Say OK replay'){
  const start=performance.now(),p='/api/session/'+sid
  await s.call(p+'/prompt','POST',{text})
  for(let i=0;i<400;i++){
    const msgs=(await s.call(p+'/message?order=desc&limit=2')).data
    const last=msgs.find(x=>x.type==='assistant'&&x.time.completed)
    if(last){
      if(last.content?.map(x=>x.text).join('')!=='OK replay')throw Error(JSON.stringify(last).slice(0,800))
      return performance.now()-start
    }
    await delay(5)
  }
  throw Error('No completion in '+p)
}
