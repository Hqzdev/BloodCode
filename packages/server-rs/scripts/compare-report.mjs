// Make a standalone report from this suite's CSV samples. No profiles or server URLs.
import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
const [folder,platform]=process.argv.slice(2)
assert(['macOS arm64','Windows x64'].includes(platform))
const samples=new Map()
function read(file,add){
  const [header,...lines]=fs.readFileSync(path.join(folder,file),'utf8').trim().split(/\r?\n/)
  const cols=header.split(',')
  for(const line of lines){
    const row=line.split(',')
    assert(row.length===cols.length)
    const v=Object.fromEntries(cols.map((k,i)=>[k,row[i]]))
    assert(['BloodCode','OpenCode','Windows05'].includes(v.variant))
    add(v,(k,val)=>{
      const key=v.variant+'/'+k
      if(!samples.has(key))samples.set(key,[])
      assert(val!==''&&Number.isFinite(Number(val))&&Number(val)>=0)
      samples.get(key).push(Number(val))
    })
  }
}
read(platform==='Windows x64'?'api.csv':'samples.csv',(v,add)=>add(v.metric,v.value))
read('desktop.csv',(v,add)=>{for(const k of ['frame.first.presented','server.answered','content.live'])add(k,v[k])})
read('terminal.csv',(v,add)=>{for(const k of ['cliVersion','ptyEcho'])add(k,v[k])})
const metrics=[
  ['Запуск и окно',[
    ['start','Сервер с заполненной базой'],
    ['frame.first.presented','Первый кадр'],
    ['server.answered','Ответ сервера при запуске окна'],
    ['content.live','Готовность содержимого окна']]],
  ['Терминал',[
    ['cliVersion','Команда --version'],
    ['ptyEcho','Запуск PTY и ответ команды']]],
  ['Проекты и чаты',[
    ['firstFind','Первый поиск после запуска'],['find','Повторный поиск'],
    ['info','Сведения о сервере'],['projects','Список проектов'],
    ['sessions500','Список из 500 сессий'],['history80','История из 80 сообщений'],
    ['list100','Список из 100 файлов']]],
  ['Имитатор модели',[
    ['batch1','Один запрос'],['batch4','4 одновременных запроса'],['batch8','8 одновременных запросов']]]
]
const n=samples.get('OpenCode/start').length
assert(n>0)
const data={}
for(const list of metrics)for(const [id] of list[1]){
  data[id]={}
  for(const v of ['OpenCode','BloodCode','Windows05']){
    const xs=samples.get(v+'/'+id)
    if(!xs&&v==='Windows05')continue
    assert(xs?.length===n&&xs.every(x=>x>0),v+'/'+id)
    xs.sort((a,b)=>a-b)
    data[id][v]=[(xs[(n-1)>>1]+xs[n>>1])/2,xs[Math.ceil(.95*n)-1]]
  }
}
const rss=['OpenCode','BloodCode'].map(v=>samples.get(v+'/rssMiB')[0])
const hasWin=!!data.start.Windows05
const html=`<!doctype html><html lang="ru"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>BloodCode · Сравнение с OpenCode</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#110f11;color:#faf6f6;font:15px/1.5 system-ui,sans-serif;font-variant-numeric:tabular-nums}main{max-width:1010px;margin:auto;padding:44px 26px 70px}
header,.toolbar,.pair,.heading{display:flex;align-items:center;justify-content:space-between;gap:12px;flex-wrap:wrap}
.brand{font-size:24px;font-weight:800;letter-spacing:-.8px;display:flex;align-items:center}.brand:before{content:'';border:5px solid #ff465d;border-bottom-color:#b4213a;height:17px;width:11px;margin-right:10px;border-radius:4px;background:white}
em{font-style:normal;color:#ff6075}h1{font-size:clamp(29px,4vw,47px);letter-spacing:-1.6px;line-height:1.13;margin:42px 0 12px}h2{font-size:19px;margin:0 0 13px}p,small,header{color:#bfb5ba}header{font-weight:550;color:#fff}small{font-size:13px}p{max-width:780px;margin:8px 0}
.toolbar{padding:21px 0 13px}.switch{display:flex;gap:4px;background:#272226;padding:4px;border-radius:20px}
button{color:#eee;background:transparent;font:inherit;font-size:13px;cursor:pointer;border:none;padding:7px 15px;border-radius:20px}button[aria-pressed=true]{color:white;background:#9e2137}
.legend{display:flex;gap:18px;font-size:13px;align-items:center;flex-wrap:wrap}.legend span::before{content:'';display:inline-block;width:10px;height:10px;border-radius:10px;background:#a49ea2;margin-right:7px}.legend span+span::before{background:#ff4d65}
section{margin:15px 0;border-radius:23px;border:1px solid #362e32;background:#1b181b;padding:23px 26px}
.row{display:grid;grid-template-columns: minmax(180px,1fr) minmax(120px,1.4fr) 85px 85px 85px;gap:16px;align-items:center;border-top:1px solid #342e31;padding:17px 0}.row:last-child{padding-bottom:0}
.val{text-align:right;font-size:15px}.old{color:#cbc3c7}.good{color:#9edbb6}.bad{color:#ffb467}.bars{display:grid;gap:5px}i{height:6px;border-radius:4px;background:#a49ea2;transition:width .18s ease-out}i+i{background:#ff4d65}
summary{cursor:pointer}details{margin-top:24px}details p{font-size:14px}a{color:#ff91a0}strong{font-weight:600}.panel{padding:20px 0}.note{font-size:14px}
@media(max-width:740px){main{padding:24px 14px}section{padding:18px}.row{grid-template-columns:1fr 70px 70px 68px;gap:8px}.label{grid-column:1/-1}.val{font-size:14px}button{padding:7px 11px}h1{margin-top:30px}}
@media(prefers-reduced-motion:reduce){i{transition:none}}
</style><main><header><div class="brand"><em>Blood</em>Code</div><small>${platform} &nbsp;·&nbsp; ${n} прогонов</small></header>
<h1>Сколько времени занимает работа</h1>
<p>${platform==='Windows x64'?'Замеры на Windows x64. Результатов запуска на Mac пока нет.':'Замеры на Apple Silicon.'} Время в миллисекундах. Чем короче полоса, тем быстрее операция. У каждой строки своя шкала.</p>
<div class="toolbar">
<div class="legend"><span>OpenCode 2.7.0</span><span>BloodCode 0.5.0 с Blood</span></div>
<div class="switch"><button id="med" aria-pressed="true">Медиана</button><button id="slow" aria-pressed="false">95-й процентиль</button></div>
</div>
<small id="hint"></small>
<div id="results"></div>
<section><h2>Память сервера</h2><p>После серии чтений процесс OpenCode занимал ${rss[0].toFixed(1)} МиБ, BloodCode занимал ${rss[1].toFixed(1)} МиБ. Измерен RSS в один момент времени. Интерфейс, дочерние процессы и модель сюда не входят.</p></section>
<details open><summary>Как проходило сравнение</summary>
<p>Использовались временные профили с 40 проектами, 4 800 сессиями, 10 000 сообщениями и 8 000 файлами. После прогрева приложения запускались по очереди. Rune фиксировал готовность окна при уже работающем сервере.</p>
<p>Терминальный тест измерял создание PTY, изменение размера, получение билета, подключение по WebSocket и ответ команды. Для запросов к модели локальный имитатор каждый раз выдавал один и тот же текст. Скорость Qwen и качество ответов здесь не оценивались.</p>
${hasWin?'<p>Под строками API указаны также результаты BloodCode 0.5 для Windows до подключения Blood. Большая часть выигрыша в запуске сервера была уже в той версии. В тестах API и окна участвовала промежуточная сборка. Проверки CLI и PTY прошли после переноса управления буфером терминала.</p>':''}
</details>
</main><script>
const metrics=${JSON.stringify(metrics)},data=${JSON.stringify(data)}
const format=x=>x.toLocaleString('ru-RU',{minimumFractionDigits:2,maximumFractionDigits:2})
const get=id=>document.getElementById(id)
function render(p){
 get('med').setAttribute('aria-pressed',String(!p));get('slow').setAttribute('aria-pressed',String(!!p));
 get('hint').textContent=p?'95-й процентиль по методу ближайшего ранга. ${n<=19?"Для этой выборки это самый медленный прогон.":""}':'Медиана показывает середину ряда. Справа указано изменение времени относительно OpenCode.'
 get('results').innerHTML=metrics.map(([group,items])=>'<section><h2>'+group+'</h2>'+items.map(([id,label])=>{
   const d=data[id],a=d.OpenCode[p],b=d.BloodCode[p],scale=Math.max(a,b),pct=(b/a-1)*100
   return '<div class="row"><div class="label">'+label+(d.Windows05?'<br><small>До Blood · '+format(d.Windows05[p])+' мс</small>':'')+'</div><div class="bars"><i style="width:'+100*a/scale+'%"></i><i style="width:'+100*b/scale+'%"></i></div><div class="val old" title="OpenCode">'+format(a)+'</div><div class="val" title="BloodCode"><em>'+format(b)+'</em></div><strong class="val '+(pct<0?'good':'bad')+'">'+(pct>0?'+':'')+pct.toLocaleString('ru-RU',{maximumFractionDigits:1})+'%</strong></div>'
 }).join('')+'</section>').join('')
}
get('med').onclick=()=>render(0);get('slow').onclick=()=>render(1);render(0)
</script></html>`
fs.writeFileSync(path.join(folder,'comparison.html'),html)
