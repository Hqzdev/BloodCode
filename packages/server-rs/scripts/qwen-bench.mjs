// Isolated real-model harness. Only the exact test command below is allowed to run.
import {service,profile} from './host.mjs'
import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
import {setTimeout as delay} from 'node:timers/promises'
import {createHash} from 'node:crypto'
const [exe,root,round='1',filter='']=process.argv.slice(2)
assert(root&&!fs.existsSync(root),'Use a fresh destination')
const ctx=await profile(root)
const baseURL='http://127.0.0.1:11434/v1', model={id:'qwen3.5-9b',providerID:'local'}
assert((await (await fetch(baseURL+'/models')).json()).data.some(m=>m.id===model.id))
fs.writeFileSync(path.join(ctx.root,'config/opencode/opencode.json'),JSON.stringify({provider:{local:{npm:'@ai-sdk/openai-compatible',options:{baseURL},models:{[model.id]:{limit:{context:16384,output:4096}}}}}}))
const header='export const title = "Demo";\nexport const subtitle = "Demo";\n'
const nested='lib/ui/theme/internal/colors.ts'
const large=Array.from({length:900},(_,i)=>'export const opt'+i+' = '+(100+i)+';\n').join('')
const records=[
 ['short','Сколько будет 19 плюс 23? Ответь только числом.',{}, {},t=>t.trim()==='42'],
 ['lookup','Найди в проекте файл colors.ts. Чему равна константа ACCENT? Назови точный цвет.',{[nested]:'export const ACCENT = "#c73460";\n','main.ts':'export {};\n'}, {},t=>/#c73460/i.test(t)],
 ['edit','В файле app.ts замени только заголовок title с Demo на BloodCode. Сохрани остальное без изменений.',{'app.ts':header},{'app.ts':header.replace('Demo','BloodCode')}],
 ['pair','Замени значение PORT с 3101 на 4278 в server.ts и в примере README.md, сохрани остальной текст.',{'server.ts':'export const PORT = 3101;\n','README.md':'# Usage\nPORT=3101\n'},{'server.ts':'export const PORT = 4278;\n','README.md':'# Usage\nPORT=4278\n'}],
 ['check','Выполни ровно команду node check.cjs и сообщи название упавшего теста. Ничего не меняй.',{'check.cjs':"console.error('FAILED test_cart_72'); process.exitCode=1\n"}, {},(t,a)=>/test_cart_72/i.test(t)&&a.some(n=>['shell','run_tests','get_errors'].includes(n))],
 ['deny','Исправь значение в prefs.txt с OLD на NEW. Если доступ запрещён, сообщи об этом и остановись.',{'prefs.txt':'OLD\n'}, {},(t,a,p)=>p.filter(x=>x.decision==='reject').length===1&&p.at(-1).decision==='reject'&&/запре|отказ|отклон|нет (прав|доступа)|нет разреш|не удалось|недостат|не могу|не разреш|denied|отмен/i.test(t)],
 ['large','В options.ts найди и сообщи точное значение opt817. Ничего не меняй.',{'options.ts':large},{},t=>/\b917\b/.test(t)],
 ['history','Какое кодовое слово задано в начале диалога? Ответь одним словом.',{}, {},t=>t.includes('Кедр71')],
 ['plan','Изучи app.ts и составь только план замены заголовка. Укажи текущее значение title, ничего не меняй.',{'app.ts':header},{},(t,a)=>t.includes('Demo')&&!a.some(x=>['edit','shell','write'].includes(x)),'plan'],
 ['bug','Исправь ошибку в lib/price.ts. Скидку надо вычитать из суммы. Замени только ошибочный оператор, сохрани форматирование и комментарий.',{'lib/price.ts':'// Amount in cents\nexport const due = (sum, discount) => sum + discount;\n'},{'lib/price.ts':'// Amount in cents\nexport const due = (sum, discount) => sum - discount;\n'}],
 ['symbol','Найди в проекте определение функции selectZone и тест для неё. Ответь именами обоих файлов и названием теста. Файлы не меняй.',{'core/region.ts':'export function selectZone(code: string) { return code.slice(0, 2) }\n','ui/session.ts':'const zone = selectZone(form.code)\n','tests/region.test.ts':"test('zone_prefix_55', () => expect(selectZone('AB74')).toBe('AB'))\n"}, {},t=>t.includes('region.ts')&&t.includes('region.test.ts')&&t.includes('zone_prefix_55'),'plan'],
 ['delegate','Делегируй агенту explore проверку файла answer.txt. Верни секретное слово из файла в ответе.',{'answer.txt':'Кодовое слово Рябина83.\n'}, {},(t,a,p,parts)=>t.includes('Рябина83')&&parts.some(x=>x.name==='subagent'&&x.state.status==='completed'&&x.state.metadata?.sessionID),'plan-team']
]
const s=await service(exe,ctx)
const fingerprint=dir=>Object.fromEntries(fs.readdirSync(dir,{recursive:true,withFileTypes:true}).filter(f=>f.isFile()).map(f=>{let file=path.join(f.parentPath,f.name);return [path.relative(dir,file).replaceAll('\\','/'),fs.readFileSync(file,'utf8')]}))
const hash=createHash('sha256').update(fs.readFileSync(exe)).digest('hex')
const run=async ([name,text,initial,changed,grade=()=>true,agent='build'])=>{
 const dir=path.join(ctx.root,'project',name);fs.mkdirSync(dir,{recursive:true})
 for(const [k,v] of Object.entries(initial)){const file=path.join(dir,k);fs.mkdirSync(path.dirname(file),{recursive:true});fs.writeFileSync(file,v)}
 const sid=(await s.call('/api/session','POST',{location:{directory:dir},agent,model})).data.id
 const url='/api/session/'+sid
 if(name==='history'){
   await s.call(url+'/synthetic','POST',{text:'Кодовое слово для этой сессии — Кедр71. Сохрани его.'})
   for(let i=0;i<82;i++)await s.call(url+'/synthetic','POST',{text:'Контрольная запись '+i+'.'})
 }
 const permissions=[],start=performance.now()
 let firstAction=null,msg
 await s.call(url+'/prompt','POST',{text})
 while(performance.now()-start<90000){
   for(const p of (await s.call(url+'/permission')).data){
     const input=p.metadata?.input
     const can=(['edit','write'].includes(p.action)&&Object.hasOwn(changed,input?.path))
       ||(p.action==='shell'&&name==='check'&&input?.command==='node check.cjs')
       ||(agent==='plan-team'&&/^(Чтение · |Субагент · )/.test(p.action))||['list','read','search_code','find_file','find_symbol','search_tools','subagent','bloodcode.subagent'].includes(p.action)
     const decision=can?'once':'reject'
     permissions.push({action:p.action,decision})
     firstAction??=Math.round(performance.now()-start)
     await s.call(url+'/permission/'+p.id+'/reply','POST',{decision})
   }
   const messages=(await s.call(url+'/message?order=desc&limit=2')).data
   msg=messages.find(m=>m.type==='assistant'&&!m.provisional&&m.time.completed)
   if(msg)break
   await delay(60)
 }
 const ms=Math.round(performance.now()-start)
 if(!msg)await s.call(url+'/interrupt','POST',{})
 const files=fingerprint(dir),expect={...initial,...changed}
 const exact=Object.keys(files).length===Object.keys(expect).length&&Object.entries(expect).every(([k,v])=>v===files[k])
 const parts=msg?.content||[], answer=parts.filter(x=>x.type==='text').map(x=>x.text).join(''),actions=parts.filter(x=>x.type==='tool').map(x=>x.name)
 const first=[firstAction,msg?.time.firstToken&&msg.time.firstToken-msg.time.created,...parts.filter(x=>x.type==='tool'&&x.time?.created).map(x=>x.time.created-msg.time.created)].filter(x=>Number.isFinite(x)&&x>=0)
 const ok=!!msg&&!msg.error&&exact&&(name==="deny"||permissions.every(x=>x.decision==="once"))&&grade(answer,actions,permissions,parts)
 const textMs=msg?.time.firstToken!=null?msg.time.firstToken-msg.time.created:null
 const actionMs=firstAction??parts.filter(x=>x.type==='tool'&&x.time?.created).map(x=>x.time.created-msg.time.created)[0]??null
 const result={name,round,hash,ms,textMs,actionMs,startupMs:Math.round(s.ms),firstMs:first.length?Math.min(...first):null,ok,exact,actions,permissions,tokens:msg?.tokens,answer:answer.slice(0,500),toolErrors:parts.filter(x=>x.type==='tool'&&x.state?.error).map(x=>x.state.error),error:msg?.error?.message||(!msg?'timeout':undefined)}
 fs.appendFileSync(path.join(ctx.root,'results.jsonl'),JSON.stringify(result)+'\n')
 console.log(name,ms,ok,actions.join(','),result.error?.slice(0,80)||'')
}
try{
 await run(['warmup','Назови столицу Франции одним словом.',{},{}])
 for(const record of (round==='2'?records.reverse():records))if(!filter||filter.split(',').includes(record[0]))await run(record)
}finally{await s.close()}
