import {profile,service} from './host.mjs'
import {spawn} from 'node:child_process'
import {once} from 'node:events'
import net from 'node:net'
import fs from 'node:fs'
import path from 'node:path'
import {fileURLToPath} from 'node:url'
import assert from 'node:assert/strict'
const [exe,root,repo='../..']=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'New test profile required')
const ctx=await profile(root),s=await service(exe,ctx)
const server=net.createServer(c=>{c.on('error',()=>{});c.pipe(c)})
try{
  server.listen(0,'127.0.0.1');await once(server,'listening')
  const proc=spawn('bun',[fileURLToPath(new URL('links.ts',import.meta.url)),ctx.registration,path.resolve(repo),String(server.address().port)],{env:ctx.env,windowsHide:true,stdio:'inherit'})
  assert.equal((await once(proc,'exit'))[0],0)
}finally{
  server.close()
  await s.call('/api/dispose','POST').catch(()=>{})
  await s.close()
}
