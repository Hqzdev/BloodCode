// Check consistency across killed/restarted services in a disposable directory.
import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import {DatabaseSync} from 'node:sqlite'
import {profile,service} from './host.mjs'
import {replay,create,turn} from './replay.mjs'
const [exe,out]=process.argv.slice(2)
assert(out&&!fs.existsSync(out),'Expected a new directory')
const ctx=await profile(out),fixture=await replay()
fixture.setup(ctx)
let s,ids=[]
try{
  for(let cycle=0;cycle<5;cycle++){
    s=await service(exe,ctx)
    for(let batch=0;batch<5;batch++){
      const created=await Promise.all(Array.from({length:8},(_,j)=>create(s,path.join(ctx.root,'project'),'Cycle '+cycle+' group '+batch+' item '+j)))
      await Promise.all(created.map(sid=>turn(s,sid)))
      ids.push(...created)
    }
    await s.close()
  }
  s=await service(exe,ctx)
  const all=await s.call('/api/session?limit=500')
  assert.equal(all.data.length,200)
  for(let i=0;i<ids.length;i+=8)await Promise.all(ids.slice(i,i+8).map(async id=>{
    const msgs=await s.call('/api/session/'+id+'/message?order=asc')
    assert.equal(msgs.data.length,2)
    assert.equal(msgs.data[1].content[0].text,'OK replay')
  }))
  const db=new DatabaseSync(path.join(ctx.root,'data/opencode/opencode.db'),{readOnly:true})
  assert.equal(db.prepare('PRAGMA integrity_check').get().integrity_check,'ok')
  assert.equal(db.prepare('PRAGMA foreign_key_check').all().length,0)
  assert.equal(db.prepare('SELECT count(*) n FROM session_message').get().n,400)
  db.close()
  console.log('OK 5 forced restarts after completed batches, 200 concurrent-session turns in groups of 8, 400 retained messages, SQLite integrity and foreign keys')
}finally{await s?.close();fixture.close()}
