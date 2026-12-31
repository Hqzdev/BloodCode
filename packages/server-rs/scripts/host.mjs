import {spawn} from "node:child_process"
import fs from "node:fs"
import path from "node:path"
import {setTimeout as delay} from "node:timers/promises"
import net from "node:net"
export function nativeBinary(folder,kind) {
  const file = kind === 'gui' ? 'BloodCode.exe' : 'bloodcode-server.exe'
  if (fs.existsSync(path.join(folder,file))) return file
  return kind === 'gui' ? 'OpenCode-Native.exe' : 'opencode-server.exe'
}
export const safeEnv = (root) => {
  const env=Object.fromEntries(Object.entries(process.env).filter(([k])=>! /^(OPENCODE_|RUNE_|BLOODCODE_|BLOOD_|.*_API_KEY$|.*_TOKEN$|.*_SECRET$)/i.test(k)))
  for(const name of ["config","data","state","cache"]) env["XDG_"+name.toUpperCase()+"_HOME"]=path.join(root,name)
  return {...env, RUNE_DIRS_ROOT:path.join(root,"rune"),OPENCODE_DISABLE_AUTOUPDATE:"1",OPENCODE_DISABLE_TELEMETRY:"1",OPENCODE_DISABLE_PROJECT_CONFIG:"1",OPENCODE_DISABLE_DEFAULT_PLUGINS:"1",OPENCODE_DISABLE_MODELS_FETCH:"1", OPENCODE_NATIVE_PROFILE:root}
}
export async function port(){
  const server=net.createServer()
  await new Promise((resolve,reject)=>server.once('error',reject).listen(0,'127.0.0.1',resolve))
  const p=server.address().port
  await new Promise(r=>server.close(r))
  return p
}
export async function profile(root,p=0){
  root=path.resolve(root)
  const env=safeEnv(root)
  const config=path.join(env.XDG_CONFIG_HOME,"opencode")
  fs.mkdirSync(config,{recursive:true})
  fs.mkdirSync(path.join(root,"project"),{recursive:true})
  if(!p)p=await port()
  fs.writeFileSync(path.join(config,'service.json'),JSON.stringify({hostname:'127.0.0.1',port:p}))
  return {root,p,env,registration:path.join(env.XDG_STATE_HOME,'opencode','service.json')}
}
export async function service(exe,ctx,opts={}){
  const {root,env,p,registration}=ctx
  const stderr=fs.openSync(path.join(root,"service.log"),"a")
  const started=performance.now()
  const child=spawn(path.resolve(exe),['serve','--service'],{env:{...env,...opts},windowsHide:true,cwd:path.join(root,'project'),stdio:['ignore','ignore',stderr]})
  fs.closeSync(stderr)
  const close=async()=>{if(child.exitCode===null){child.kill();await Promise.race([new Promise(r=>child.once("exit",r)),delay(1000,0,{ref:false})])}}
  try{
    for(let i=0;i<2600;i++){
      if(child.exitCode!==null)throw Error("Boot failed, see "+root+" service.log")
      let meta
      try{meta=JSON.parse(fs.readFileSync(registration))}catch{}
      if(meta?.pid===child.pid && meta.url==='http://127.0.0.1:'+p){
        const headers={authorization:"Basic "+Buffer.from("opencode:"+meta.password).toString('base64')}
        const raw=async(url,method="GET",body,extra={})=>{
          const res=await fetch(meta.url+url,{method,headers:{...headers,"content-type":"application/json"},body:body?JSON.stringify(body):undefined,signal:AbortSignal.timeout(20000),...extra})
          if(res.ok&&process.env.NATIVE_COVERAGE)fs.appendFileSync(process.env.NATIVE_COVERAGE,method+' '+url.split('?')[0]+'\n')
          return res
        }
        const call=async(...args)=>{let res=await raw(...args);let s=await res.text();if(!res.ok)throw Error(args[0]+" "+res.status+" "+s.slice(0,300));return s?JSON.parse(s):undefined}
        const info=await call("/api/info").catch(()=>null)
        if(info?.pid===child.pid)return {call,raw,close,info,pid:child.pid,ms:performance.now()-started}
      }
      await delay(5)
    }
    throw Error("Server startup timeout "+root)
  }catch(e){await close();throw e}
}
