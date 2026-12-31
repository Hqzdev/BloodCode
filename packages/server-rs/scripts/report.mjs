import fs from 'node:fs'
import path from 'node:path'
import assert from 'node:assert/strict'
const [folder,output]=process.argv.slice(2)
assert(output,'node scripts/report.mjs folder-with-CSVs report.html')
const names=['stable','dev','rust']
const read=f=>fs.readFileSync(path.join(folder,f),'utf8').trim().split(/\r?\n/).map(row=>row.split(','))
const values={}
function sample(key,variant,value){
  const column=values[key]??={}
  const data=column[variant]??=[]
  data.push(Number(value))
}
for(const [variant,metric,,value] of read('samples.csv').slice(1))sample(metric,variant,value)
for(const [prefix,file] of [['cold','cold.csv'],['gui','desktop.csv']]){
  const [header,...rows]=read(file)
  for(const row of rows)for(const i of [2,3,4])sample(prefix+'.'+header[i],row[0],row[i])
}
for(const [mode,variant,trial,layout,paint,frame,input] of read('frames.csv').slice(1)){
  if(mode==='rune')continue
  sample(mode+'.layout',variant,layout)
  sample(mode+'.paint',variant,paint)
  sample(mode+'.input',variant,input)
}
const metrics={}
for(const [key,series] of Object.entries(values)){
  metrics[key]={}
  for(const variant of names){
    const a=series[variant].sort((x,y)=>x-y)
    assert((a.length===30||a.length===1)&&a.every(Number.isFinite))
    metrics[key][variant]={n:a.length,median:(a[a.length>>1]+a[(a.length-1)>>1])/2,p95:a[Math.ceil(.95*a.length)-1]}
  }
}
fs.writeFileSync(path.join(folder,'summary.json'),JSON.stringify(metrics,null,2))
const groups=[
  ['Открытие приложения',[
    ['cold.content.live','До данных с запуском сервера'],
    ['gui.content.live','До данных с готовым сервером'],
    ['cold.frame.first.presented','Первый кадр с запуском сервера'],
    ['gui.frame.first.presented','Первый кадр с готовым сервером'],
    ['cold.server.answered','Ответ запускаемого сервера в окне'],
    ['gui.server.answered','Ответ готового сервера в окне']
  ]],
  ['Rune при запуске с остановленным сервером',[
    ['cold.input','До готовности ввода'],
    ['cold.layout','Компоновка первого кадра'],
    ['cold.paint','От компоновки до отрисовки']
  ]],
  ['Сервер и локальные данные',[
    ['start','Запуск процесса до /api/info'],
    ['projects','Загрузка 40 проектов'],
    ['sessions500','500 из 4 800 сессий'],
    ['history80','80 из 10 000 сообщений'],
    ['firstFind','Первый поиск среди 8 000 файлов'],
    ['find','Повторный поиск'],
    ['list100','Каталог из 100 файлов'],
    ['info','Проверка готовности']
  ]],
  ['Локальный повтор ответа без внешнего API',[
    ['batch1','Одна сессия'],['batch4','Четыре сессии параллельно'],['batch8','Восемь сессий параллельно']
  ]],
  ['Рабочий набор процесса сервера · одна серия',[
    ['rssMiB','После чтения данных'],['totalPeakMiB','Пик за весь тест']
  ]]
]
const html=`<!doctype html><html lang="ru"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
<title>OpenCode Native · Windows x64</title>
<style>
*{box-sizing:border-box}body{margin:0;background:#f5f6f5;color:#1b292e;font:16px/1.5 "Segoe UI",system-ui,sans-serif}
main{max-width:1060px;margin:auto;padding:42px 5vw 70px}header{border-top:4px solid #007869;padding-top:22px}
small{color:#47616d;font-size:13px;letter-spacing:.08em;font-weight:600}h1{font-size:clamp(34px,5vw,56px);line-height:1.1;margin:12px 0;letter-spacing:-.04em}h2{font-size:21px;line-height:1.25;margin:33px 0 14px}
p{max-width:800px;color:#47565d}nav{display:flex;align-items:center;gap:8px;flex-wrap:wrap;position:sticky;top:0;background:#f5f6f5;padding:12px 0;z-index:5;border-bottom:1px solid #d4dddf}
button{font:600 14px "Segoe UI";padding:8px 15px;border-radius:6px;border:1px solid #9caaae;background:white;color:#234;cursor:pointer}button[aria-pressed=true]{background:#17363d;color:white;border-color:#17363d}
nav span{margin-left:auto;font-size:13px;color:#53636b}.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(355px,100%),1fr));gap:13px}
article{background:#fff;border:1px solid #d9e0e0;border-radius:10px;padding:18px}h3{font:600 16px "Segoe UI";margin:0 0 17px}.row{display:grid;align-items:center;grid-template-columns:86px 1fr 96px;gap:9px;margin:8px 0;font-size:13px}b{font-variant-numeric:tabular-nums;font-weight:600;text-align:right}i{background:#eef1f2;height:12px;border-radius:2px;overflow:hidden}em{display:block;height:100%;background:#99aab4}.dev em{background:#435d84}.rust em{background:#00856e}.rust{font-weight:700;color:#006853}footer{font-size:14px;border-top:1px solid #cfdadc;margin-top:30px}a{color:#006552}
@media print{body{background:white}nav{position:static}article{break-inside:avoid}button{display:none}}
</style><main>
<header><small>WINDOWS X64 · РЕВИЗИЯ 5e57df8701</small><h1>OpenCode Native</h1>
<p>Сравнение трёх локальных сборок. Для каждого сценария использована своя шкала. Короткая полоса означает меньшую задержку или меньший объём памяти.</p>
<p>Версия 0.2.0-native. Во всех группах API есть обработчики Rust. Поддержка отдельных режимов ограничена. Задержка облачных моделей в измерения не входит.</p></header>
<nav><button aria-pressed="true" id="median">Медиана</button><button aria-pressed="false" id="p95">95-й процентиль</button><span>30 запусков на вариант · меньше лучше</span></nav>
<div id="charts" aria-live="polite"></div>
<footer><p>Время запуска окна измерено по меткам Rune. Сервер проверялся отдельно локальными HTTP-запросами. Чат использовал один и тот же поток из трёх фрагментов. Память измерена в Windows для процесса сервера. Подробнее в <a href="Сравнение-OpenCode.md">отчёте</a> и <a href="API-coverage.csv">списке операций</a>.</p></footer>
</main>
<script>
const data=${JSON.stringify(metrics)},groups=${JSON.stringify(groups)}
const format=new Intl.NumberFormat('ru-RU',{maximumFractionDigits:2,minimumFractionDigits:2})
function render(mode){
  for(const b of document.querySelectorAll('button'))b.setAttribute('aria-pressed',String(b.id===mode))
  const root=document.getElementById('charts')
  root.replaceChildren()
  function add(p,t,s,cl){const node=document.createElement(t);if(s)node.textContent=s;if(cl)node.className=cl;p.append(node);return node}
  for(const [title,metrics] of groups){
    add(root,'h2',title)
    const grid=add(root,'div',null,'grid')
    for(const [key,caption] of metrics){
      const a=add(grid,'article');add(a,'h3',caption)
      const x=data[key],max=Math.max(...Object.values(x).map(v=>v[mode]))
      for(const [name,label] of [['stable','TS 2.7.0'],['dev','TS 5e57df'],['rust','Rust']]){
        const row=add(a,'div',null,'row '+name),value=x[name][mode]
        add(row,'span',label);const bar=add(add(row,'i'),'em')
        bar.style.width=100*value/max+'%'
        add(row,'b',format.format(value)+(key.endsWith('MiB')?' МиБ':' мс'))
      }
    }
  }
}
for(const b of document.querySelectorAll('button'))b.onclick=()=>render(b.id)
render('median')
</script></html>`
fs.writeFileSync(output,html)
