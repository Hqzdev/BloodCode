import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
const [warm,cold,ab,out]=process.argv.slice(2)
const rows=['mode,variant,trial,layout_ms,paint_ms,frame_ms,input_ms,live_ms']
for(const [mode,dir,variants] of [['warm',warm,['stable','dev','rust']],['cold',cold,['stable','dev','rust']],['rune',ab,['before','after']]]){
  const csv=fs.readFileSync(path.join(dir,{warm:'desktop',cold:'cold',rune:'rune'}[mode]+'.csv'),'utf8').trim().split(/\r?\n/)
  for(const name of variants){
    const sample=csv.map(x=>x.split(',')).filter(r=>r[0]===name)
    const traces=fs.readFileSync(path.join(dir,name,'trace.jsonl'),'utf8').trim().split(/\r?\n/).map(JSON.parse)
    assert.equal(traces.length,sample.length+1)
    for(const [i,{marks_ns:m}] of traces.slice(1).entries()){
      const t=(k)=>m[k]/1e6
      const vals=[t('frame.first.layout')-t('frame.first.begin'),t('frame.first.painted')-t('frame.first.layout'),t('frame.first.presented'),t('input.ready'),t('content.live')]
      assert(vals.every(v=>Number.isFinite(v)&&v>=0))
      assert.equal(vals[2],+sample[i][2])
      assert.equal(vals[4],+sample[i][4])
      rows.push([mode,name,i,...vals.map(x=>x.toFixed(4))].join(','))
    }
  }
}
fs.writeFileSync(out,rows.join('\n')+'\n')
