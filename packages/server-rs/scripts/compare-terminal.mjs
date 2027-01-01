// Authenticated PTY echo, including process spawn, ticket, resize and WebSocket.
import {profile,service} from './host.mjs'
import fs from 'node:fs'
import assert from 'node:assert/strict'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
const [original,server,cli,out,n='15']=process.argv.slice(2)
assert(out&&!fs.existsSync(out)&&Number(n)>0)
const win=process.platform==='win32'
const jobs=[]
async function terminal({ctx,s}){
  const loc='location%5Bdirectory%5D='+encodeURIComponent(path.join(ctx.root,'project'))
  const reg=JSON.parse(fs.readFileSync(ctx.registration))
  const start=performance.now()
  const body=win?{command:'cmd.exe',args:['/d','/q']}:{command:'/bin/zsh',args:['-f']}
  const {data}=await s.call('/api/pty?'+loc,'POST',body)
  assert(data.id)
  const endpoint='/api/pty/'+data.id
  let socket
  try {
    await s.call(endpoint+'?'+loc,'PUT',{size:{rows:32,cols:96}})
    const {data:{ticket}}=await s.call(endpoint+'/connect-token?'+loc,'POST',undefined,{headers:{authorization:'Basic '+Buffer.from('opencode:'+reg.password).toString('base64'),'x-opencode-ticket':'1'}})
    const uri=reg.url.replace('http:','ws:')+endpoint+'/connect?'+loc+'&ticket='+encodeURIComponent(ticket)
    await new Promise((resolve,reject)=>{
      socket=new WebSocket(uri)
      socket.binaryType='arraybuffer'
      let text=''
      const timeout=setTimeout(()=>reject(Error('No PTY echo')),10000)
      socket.onopen=()=>socket.send(win?'echo BC_%PROCESSOR_ARCHITECTURE%\r':"printf 'BC_%s\\n' ready\r")
      socket.onerror=()=>{clearTimeout(timeout);reject(Error('Failed to connect'))}
      socket.onmessage=({data})=>{
        const chunk=Buffer.from(data).toString()
        if(chunk.includes('\x1b[6n'))socket.send('\x1b[1;1R')
        text+=chunk
        if(text.includes(win?'BC_AMD64':'BC_ready')){clearTimeout(timeout); resolve()}
      }
    })
    return performance.now()-start
  }finally{
    socket?.close()
    await s.call(endpoint+'?'+loc,'DELETE')
  }
}
try{
  fs.mkdirSync(out,{recursive:true})
  const csv=path.join(out,'terminal.csv')
  fs.writeFileSync(csv,'variant,trial,cliVersion,ptyEcho\n')
  for(const [name,backend,client] of [['OpenCode',original,original],['BloodCode',server,cli]]){
    const ctx=await profile(path.join(out,name))
    const s=await service(backend,ctx)
    jobs.push({name,ctx,s,client:path.resolve(client)})
  }
  for(let i=-1;i<Number(n);i++)for(const job of (i%2?[...jobs].reverse():jobs)){
    const start=performance.now()
    const text=execFileSync(job.client,['--version'],{env:job.ctx.env,cwd:job.ctx.root,encoding:'utf8',timeout:15000,windowsHide:true})
    const elapsed=performance.now()-start
    assert(text.trim())
    const line=[job.name,i,elapsed,await terminal(job)].join(',')
    if(i>=0)fs.appendFileSync(csv,line+'\n')
    console.log(line)
  }
}finally{for(const {s} of jobs)await s.close()}
