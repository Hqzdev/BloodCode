// Run under Bun alongside links.mjs. Loads the project's TS worker implementation at the same revision.
import assert from "node:assert/strict"
import path from "node:path"
import fs from "node:fs"
import crypto from "node:crypto"
import {pathToFileURL} from "node:url"
const [regPath,sourceRoot,port]=process.argv.slice(2)
const mod=(s:string)=>import(pathToFileURL(path.resolve(sourceRoot,"packages/core",s)).href)
const {Effect}=await mod("node_modules/effect/dist/index.js")
const {Link}=await mod("src/machine/link.ts")
const {Identity}=await mod("src/machine/identity.ts")
const {Frames}=await mod("src/machine/frames.ts")
const reg=JSON.parse(fs.readFileSync(regPath,"utf8"))
const auth="Basic "+Buffer.from("opencode:"+reg.password).toString("base64")
const pathPrefix="/api/experimental/"
const root=reg.url+pathPrefix
const record=(p:string)=>{if(process.env.NATIVE_COVERAGE)fs.appendFileSync(process.env.NATIVE_COVERAGE,p+'\n')}
async function call(route:string,method="GET",obj?:unknown){
  let res=await fetch(root+route,{method,headers:{Authorization:auth,"Content-Type":"application/json"},body:obj?JSON.stringify(obj):undefined})
  if(!res.ok)throw Error(route+" HTTP "+res.status+" "+await res.text())
  record(method+" "+pathPrefix+route.split("?")[0]);return res.status===204?null:await res.json()
}
async function socket(route:string,headers:Record<string,string>={}){
  const ws=new WebSocket(root.replace("http:","ws:")+route,{headers})
  ws.binaryType="arraybuffer"
  const queue:Uint8Array[]=[],pending:Function[]=[]
  ws.onmessage=e=>{
    const bytes=new Uint8Array(e.data)
    if(pending.length)pending.shift()!(bytes)
    else queue.push(bytes)
  }
  ws.onclose=()=>{while(pending.length)pending.shift()!(null)}
  await new Promise((ok,err)=>{ws.onopen=ok;ws.onerror=()=>err(Error("Socket failed "+route))})
  const next=async()=>{const b=queue.shift()??await new Promise<Uint8Array>(ok=>pending.push(ok));assert(b,"Socket closed");return b}
  return {ws,next}
}
const timeout=setTimeout(()=>{console.error("Socket test timeout");process.exit(1)},20000)
try{
  const target={host:"127.0.0.1",port:Number(port)},connectionID="test"
  const b="browser/tunnel"
  await call(b+"/grant","POST",{connectionID,target})
  const t=await call(b+"/token","POST",{connectionID,protocol:1})
  const {ws,next}=await socket(b,{"x-opencode-browser-ticket":t.ticket,"x-opencode-browser-protocol":"1","x-opencode-browser-connection":connectionID})
  const send=(kind:number,data:Buffer)=>{
    const buf=Buffer.alloc(10+data.length);buf[0]=1;buf[1]=kind;buf.writeUInt32BE(1,2);buf.writeUInt32BE(data.length,6);data.copy(buf,10);ws.send(buf)
  }
  const open=Buffer.alloc(6);open.writeUInt16BE(target.port);open.writeUInt32BE(65536,2)
  send(1,Buffer.concat([open,Buffer.from(target.host)]));assert.equal((await next())[1],2)
  send(3,Buffer.from("preview data"))
  let echo=await next();if(echo[1]===4)echo=await next()
  assert.equal(Buffer.from(echo.slice(10)).toString(),"preview data")
  record('GET '+pathPrefix+b);ws.close()
  console.log("OK preview grant, ticket, WebSocket and loopback echo")
  for(const protocol of [3,4]){
    const machine="testworker", id=Identity.fromSeed(crypto.randomBytes(32))
    const invite=(await call("machine","POST",{name:machine,reach:[]})).data
    const join=JSON.parse(Buffer.from(invite.join.slice("ocjoin_".length),"base64url").toString())
    const {ws,next}=await socket("machine/link")
    const carrier={send:(b:Uint8Array)=>Effect.sync(()=>{ws.send(b)}),receive:Effect.promise(next)}
    const peer=await Effect.runPromise(Link.dial(carrier,{home:Buffer.from(join.home,"base64url"),secret:Buffer.from(join.secret,"base64url"),identity:id}))
    assert.equal(peer.machine,machine)
    const hello={type:"hello",protocol,os:"linux",arch:"x64",home:"/tmp",instance:"test",processes:[],version:"0.2.0"}
    await Effect.runPromise(Frames.write(carrier,peer.send,Buffer.from(JSON.stringify(hello))))
    const encrypted=(buf:Uint8Array)=>Effect.runPromise(Effect.fromResult(peer.send.encrypt(buf)))
    const plain=async()=>Effect.runPromise(Effect.fromResult(peer.receive.decrypt(await next())))
    if(protocol===4){
      assert.equal((await plain())[0],0x10)
      await carrierSend(0x10,0,{version:1,controlCredit:524288,channels:[]})
    }
    async function carrierSend(k:number,c:number,v:any){
      const bytes=Buffer.concat([Buffer.from([k,0,0,0,c]),Buffer.from(JSON.stringify(v))])
      ws.send(await encrypted(bytes))
    }
    async function reply(result:any){
      let req
      if(protocol===3)req=JSON.parse(Buffer.from(await Effect.runPromise(Frames.read(carrier,peer.receive))).toString())
      else{
        let buf=await plain();while(buf[0]===0x50)buf=await plain()
        assert.equal(buf[0],0x42);req=JSON.parse(Buffer.from(buf.slice(5)).toString())
      }
      const msg={type:req.type,req:req.req,ok:true,...result}
      if(protocol===3)await Effect.runPromise(Frames.write(carrier,peer.send,Buffer.from(JSON.stringify(msg))))
      else await carrierSend(0x42,1,msg)
    }
    for(let i=0;i<20;i++){
      if((await call("machine")).data[0]?.status.type==="online")break
      await Bun.sleep(20)
    }
    assert.equal((await call("machine")).data[0].status.type,"online")
    record('GET '+pathPrefix+'machine/link')
    const [listing]=await Promise.all([call("machine/file/list?path=testworker:/tmp"),reply({result:[{name:"file.txt",type:"file"}]})])
    assert.equal(listing.data[0].path,"testworker:/tmp/file.txt")
    const ticket=(await call("machine/file/ticket?path=testworker:/tmp/file.txt","POST")).data
    const [res]=await Promise.all([fetch(ticket.url),reply({result:{bytes:"QUJD",info:{size:3,type:"file",mtimeMs:1}}})])
    assert.equal(await res.text(),"ABC");record("GET "+pathPrefix+"machine/file/read")
    assert.equal((await fetch(ticket.url)).status,401)
    const [updated]=await Promise.all([call("machine/testworker/update","POST",{version:"0.2.0"}),reply({state:"up-to-date"})])
    assert.equal(updated.data.state,"up-to-date")
    await call("machine/testworker","DELETE");ws.close()
    console.log("OK upstream Link.dial, protocol",protocol,"file listing, read ticket and simulated worker update")
  }
}finally{clearTimeout(timeout)}
