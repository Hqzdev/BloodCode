// Run with Node.js 24 to regenerate both README charts and their accessible tables.
import assert from "node:assert/strict"
import fs from "node:fs"

const groups = [
  ["Startup and desktop", "Запуск и интерфейс", [
    ["start", "Server with existing data", "Сервер с заполненной базой"],
    ["frame.first.presented", "First frame", "Первый кадр"],
    ["server.answered", "Server reply on window open", "Ответ сервера при запуске окна"],
    ["content.live", "Window content ready", "Готовность содержимого окна"],
  ]],
  ["Command line and terminal", "Командная строка и терминал", [
    ["cliVersion", "CLI startup (--version)", "Запуск CLI (--version)"],
    ["ptyEcho", "Open terminal and run command", "Терминал и ответ на команду"],
  ]],
  ["Search and local data", "Поиск и локальные данные", [
    ["firstFind", "First search in 8,000 files", "Первый поиск по 8 000 файлов"],
    ["find", "Repeat search", "Повторный поиск"],
    ["info", "Server info", "Сведения о сервере"],
    ["projects", "Project list", "Список проектов"],
    ["sessions500", "List 500 sessions", "Список из 500 сессий"],
    ["history80", "Read 80 messages", "Чтение 80 сообщений"],
    ["list100", "List 100 files", "Список из 100 файлов"],
  ]],
  ["Chat with a simulated model", "Чат с имитатором модели", [
    ["batch1", "Single request", "Один запрос"],
    ["batch4", "4 concurrent requests", "4 одновременных запроса"],
    ["batch8", "8 concurrent requests", "8 одновременных запросов"],
  ]],
]
const single = [
  ["New profile and CPU time", "Новый профиль и время CPU", [
    ["emptyBoot", "First launch with empty data", "Запуск с пустой базой"],
    ["readCpuMs", "CPU time for read tests", "Время CPU при чтении"],
    ["chatCpuMs", "CPU time for chat tests", "Время CPU в тестах чата"],
  ]],
  ["Server memory", "Память сервера", [
    ["rssMiB", "Working set after reads", "Рабочий набор после чтения"],
    ["peakMiB", "Peak through read tests", "Пик к концу тестов чтения"],
    ["privateBytesMiB", "Private bytes after reads", "Частная память после чтения"],
    ["totalPeakMiB", "Peak through chat tests", "Пик к концу тестов чата"],
  ]],
]

const data = new Map()
const file = name => new URL(name, import.meta.url)
function record(variant, metric, index, value) {
  const key = variant + "/" + metric
  if (!data.has(key)) data.set(key, [])
  const values = data.get(key)
  assert.equal(+index, values.length, key)
  assert(Number.isFinite(+value) && +value > 0, key)
  values.push(+value)
}
for (const name of ["api", "desktop", "terminal"]) {
  const [header, ...lines] = fs.readFileSync(file(name + ".csv"), "utf8").trim().split(/\r?\n/)
  const fields = header.split(",")
  for (const line of lines) {
    const row = line.split(",")
    assert.equal(row.length, fields.length)
    const [variant, metric, trial, value] = row
    if (name === "api") record(variant, metric, trial, value)
    else for (let i = 2; i < fields.length; i++) {
      if (fields[i] !== "pixels.stable") record(variant, fields[i], row[1], row[i])
    }
  }
}
function sample(variant, metric, stat) {
  const values = data.get(variant + "/" + metric)
  assert.equal(values.length, stat === "single" ? 1 : 15, metric)
  const sorted = values.toSorted((a, b) => a - b)
  return sorted[Math.ceil(sorted.length * (stat === "p95" ? 0.95 : 0.5)) - 1]
}

for (const lang of ["en", "ru"]) {
  const local = (en, ru) => lang === "en" ? en : ru
  const fmt = x => x.toFixed(2).replace(".", local(".", ","))
  const tables = []
  for (const stat of ["median", "p95", "single"]) {
    const list = stat === "single" ? single : groups
    const ms = local("ms", "мс")
    const mib = local("MiB", "МиБ")
    const title = {
      median: local("Median time", "Медиана времени"),
      p95: local("95th percentile", "95-й процентиль"),
      single: local("One observation per server", "По одному замеру на сервер"),
    }[stat]
    const sub = stat === "single" ? local("Single run", "Один прогон") : local("15 runs", "15 прогонов")
    const label = stat === "single" ? local("OC / BC", "OC / BC") : local("Speedup", "Ускорение")
    const table = ["## " + title, "", "| " + local("Operation", "Операция") +
      " | OpenCode 2.7.0 | BloodCode 0.5.0 | " + label + " |", "|:---|---:|---:|---:|"]
    const muted = "#afbacb", ink = "#f3f5fa", red = "#ff646e", grey = "#a8b7cc"
    const xml = []
    function rect(x, y, w, h, color, r = 0) {
      xml.push(`<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${r}" fill="${color}"/>`)
    }
    function text(x, y, value, size, color = ink, weight = 400, align = "start") {
      xml.push(`<text x="${x}" y="${y}" fill="${color}" font-size="${size}" font-weight="${weight}" text-anchor="${align}">${value}</text>`)
    }
    const width = 1000, height = 152 + list.reduce((sum, group) => sum + 42 + group[2].length * 51, 0)
    rect(0, 0, width, height, "#12151c", 20)
    rect(28, 27, 6, 27, red, 3)
    text(49, 50, title, 28, ink, 700)
    text(970, 48, "Windows x64   ·   " + sub, 18, muted, 500, "end")
    text(29, 91, local("Shorter bars are better. Each row has its own scale.", "Чем короче полоса, тем лучше. У каждой строки своя шкала."), 16, muted)
    for (const [x, color, name] of [[625, grey, "OpenCode"], [754, red, "BloodCode"]]) {
      rect(x, 79, 10, 10, color, 3)
      text(x + 17, 91, name, 17, color, 700)
    }
    text(970, 91, label, 16, muted, 600, "end")
    let y = 112
    for (const [en, ru, items] of list) {
      const unit = items[0][0].endsWith("MiB") ? mib : ms
      rect(18, y, 964, 36, "#202632", 7)
      text(30, y + 24, local(en, ru) + "   ·   " + unit, 17, ink, 700)
      y += 42
      for (const [key, a, b] of items) {
        const oc = sample("OpenCode", key, stat)
        const bc = sample("BloodCode", key, stat)
        const ratio = fmt(oc / bc) + "×"
        const max = Math.max(oc, bc)
        const title = local(a, b)
        table.push(`| ${title} | ${fmt(oc)} ${unit} | ${fmt(bc)} ${unit} | ${ratio} |`)
        text(30, y + 30, title, 18)
        for (const [value, dy, color] of [[oc, 12, grey], [bc, 25, red]]) {
          const length = +(value / max * 280).toFixed(3)
          rect(334, y + dy, 280, 9, "#2a303d", 3)
          rect(334, y + dy, length, 9, color, Math.min(3, length / 2))
        }
        text(734, y + 30, fmt(oc), 19, grey, 500, "end")
        text(866, y + 30, fmt(bc), 19, red, 700, "end")
        text(970, y + 30, ratio, 19, ink, 700, "end")
        y += 51
      }
    }
    const caption = local("OpenCode 2.7.0 and BloodCode 0.5.0 with Blood", "OpenCode 2.7.0 и BloodCode 0.5.0 с Blood")
    text(30, y + 13, caption, 15, muted)
    text(970, y + 13, "github.com/Hqzdev/BloodCode", 15, muted, 500, "end")
    const body = `<svg xmlns="http://www.w3.org/2000/svg" width="1000" height="${height}" viewBox="0 0 1000 ${height}" role="img" aria-labelledby="title">
<title id="title">${title} · ${caption} · Windows x64</title>
<g font-family="Arial, Helvetica, sans-serif" style="font-variant-numeric:tabular-nums">
${xml.join("\n")}
</g>
</svg>
`
    fs.writeFileSync(file(stat + "." + lang + ".svg"), body)
    tables.push(table.join("\n"))
  }
  fs.writeFileSync(file("results." + lang + ".md"), tables.join("\n\n") + "\n")
}
