// Match successful test responses to method + path using literal routes before templates.
// A smoke test is not proof of full schema or behavioral equivalence.
import fs from 'node:fs'
const [out,...inputs]=process.argv.slice(2)
if(!out||!inputs.length)throw Error('usage: coverage.mjs out.csv success-log ...')
const spec=JSON.parse(fs.readFileSync(new URL('../../protocol/openapi.json',import.meta.url)))
const rows=[]
for(const [route,group] of Object.entries(spec.paths))for(const op of Object.keys(group)){
  const method=op.toUpperCase()
  if(!['GET','POST','PATCH','PUT','DELETE','HEAD','OPTIONS'].includes(method))continue
  const path=route.split('/'),score=path.filter(x=>x&&!x.startsWith('{')&&x!=='*').length
  rows.push({route,method,path,score,seen:false})
}
const routes=rows.slice().sort((a,b)=>b.score-a.score)
for(const file of inputs)for(const record of new Set(fs.readFileSync(file,'utf8').trim().split(/\r?\n/))){
  const [method,url]=record.split(' ')
  if(!url)continue
  const parts=url.split('/')
  const row=routes.find(r=>r.method===method&&(parts.length===r.path.length||r.path.at(-1)==='*'&&parts.length>=r.path.length)&&r.path.every((x,i)=>x==='*'||x.startsWith('{')&&parts[i]||x===parts[i]))
  if(row)row.seen=true
}
const scope=route=>{
  if(/persistent-pty.*handoff/.test(route))return 'no-detached-daemon'
  if(/persistent-pty|\/terminal/.test(route))return 'process-lifetime'
  if(/machine/.test(route))return 'worker-control-v3-v4'
  if(/browser\/tunnel/.test(route))return 'loopback-preview'
  if(/debug\/heap/.test(route))return 'windows-counters'
  if(/revert/.test(route))return 'messages-only'
  if(/migration/.test(route))return 'status-only'
  if(/\/context/.test(route))return 'estimated'
  if(/generate|voice|websearch|integration|usage|\/rpc/.test(route))return 'provider-subset'
  if(/plugin/.test(route))return 'local-manifests'
  if(/automation/.test(route))return 'utc-and-local-events'
  if(/push/.test(route))return 'local-registration'
  if(/space/.test(route))return 'local-sync'
  if(/\/mcp|client-mcp/.test(route))return 'mcp-subset'
  if(/\/job/.test(route))return 'shell-jobs'
  return 'local'
}
const missing=rows.filter(x=>!x.seen)
console.log({total:rows.length,successful:rows.length-missing.length,untested:missing.length})
for(const r of missing)console.log(r.method,r.route)
fs.writeFileSync(out,['method,path,smoke_test,scope',...rows.map(r=>[r.method,r.route,r.seen?'success':'untested',scope(r.route)].join(','))].join('\n')+'\n')
