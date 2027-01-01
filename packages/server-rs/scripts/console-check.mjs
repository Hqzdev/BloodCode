import {spawn} from 'node:child_process'
import {profile,service} from './host.mjs'
import {replay} from './replay.mjs'
import assert from 'node:assert/strict'
import fs from 'node:fs'
import path from 'node:path'
const [server,client,out]=process.argv.slice(2)
assert(out&&!fs.existsSync(out))
const ctx=await profile(out)
const fixture=await replay()
fixture.setup(ctx)
ctx.env.BLOODCODE_BACKUP_DIR=ctx.root+'-archive'
const cwd=path.join(ctx.root,'project')
const call=(args,input='',status=0)=>new Promise((resolve,reject)=>{
  const cp=spawn(path.resolve(client),args,{env:ctx.env,cwd,windowsHide:true,timeout:20000})
  let text='',err=''
  cp.on('error',reject)
  cp.stdout.on('data',s=>text+=s)
  cp.stderr.on('data',s=>err+=s)
  cp.stdin.end(input)
  cp.on('close',code=>{
    if(code!==status)reject(new Error(JSON.stringify({args,code,text,err})))
    else resolve(text)
  })
})
let s
try{
  assert.match(await call(['--help']),/ultra/)
  await call(['--access','insecure'],'',1)
  s=await service(server,ctx)
  assert.match(await call(['models']),/replay\/local-model/)
  assert.match(await call(['run','--agent','plan','--model','replay/local-model','--effort','ultra','Привет']),/OK replay/)
  const id=(await call(['sessions'])).split(' ')[0]
  assert.match(id,/^ses_/)
  const info=async()=>(await s.call('/api/session/'+id)).data
  assert.equal((await info()).agent,'plan')
  assert.equal((await info()).model.variant,'ultra')
  assert.match(await call(['--session',id],'/agent build\n/effort light\n/access auto\nhello again\n/quit\n'),/OK replay/)
  assert.equal((await info()).agent,'build')
  assert.equal((await info()).model.variant,'light')
  assert.equal((await s.call('/api/session/'+id+'/message')).data.length,4)
  await call(['run','--agent','build','invoke-write'])
  assert(!fs.existsSync(path.join(cwd,'approved.txt')))
  await call(['backup'])
  await call(['verify'])
  console.log('OK help, invalid mode, models, Unicode, chat, resume, reasoning, noninteractive denial, backup and verify')
}finally{await s?.close();fixture.close()}
