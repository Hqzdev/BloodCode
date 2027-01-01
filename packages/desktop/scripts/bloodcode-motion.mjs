// Build a private Cargo path override from the locked Rune checkout. Never edit Cargo's
// cache. This catches icons built inside the kit, retained rows, menus and plugins as well
// as plain desktop views. No dependency changes or patched global Cargo configuration.
import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

import { shapes } from './bloodcode-round.mjs'

const cwd = fileURLToPath(new URL('..', import.meta.url))
const target = process.env.CARGO_BUILD_TARGET || execFileSync('rustc',['-vV'],{encoding:'utf8'}).match(/^host: (\S+)/m)?.[1]
if (!target) throw Error('Missing Rust host target')
const meta = JSON.parse(execFileSync('cargo', ['metadata','--locked','--format-version','1','--filter-platform',target],
  {cwd, windowsHide:true, maxBuffer:96*1024*1024, encoding:'utf8', stdio:['ignore','pipe','inherit']}))
const el = meta.packages.find(p => p.name === 'rune-el')
const rev = el.source.split('#').at(-1)
if (!/^[a-f0-9]{40}$/.test(rev)) throw Error('Expected a pinned Rune checkout')
const root = path.join(meta.target_directory, 'bloodcode-motion', rev)
const read = file => fs.readFileSync(file,'utf8').replaceAll('\r\n','\n')
const write = (file, data) => {
  fs.mkdirSync(path.dirname(file), {recursive:true})
  const bytes = Buffer.isBuffer(data) ? data : Buffer.from(data)
  if (!fs.existsSync(file) || !fs.readFileSync(file).equals(bytes)) fs.writeFileSync(file,bytes)
}
function replaceOnce(text, from, to) {
  if (text.split(from).length !== 2) throw Error('Rune changed, review the animation hook at '+from)
  return text.replace(from,to)
}

const depth = 0.06
function override(pkg) {
  const src = path.dirname(pkg.manifest_path)
  const dest = path.join(root,pkg.name)
  // Preserve the exact source and feature set of all dependencies, including inherited flags.
  const workspace = read(path.join(src,'../../Cargo.toml'))
  const manifest = read(pkg.manifest_path)
    .replace(/features = \[\n([\s\S]*?)\n\] \}/g, (_, flags) => 'features = ['+flags.trim().replace(/\s+/g,' ')+'] }')
    .replace(/^(edition|license)\.workspace = true$/gm, (_, key) => workspace.split('\n').find(l=>l.startsWith(key+' = ')))
    .replace(/\[lints\]\s*workspace = true/, '[workspace]')
    .replace(/^([\w-]+) = \{ workspace = true(.*) \}$/gm, (_, name, extra) => {
      const dep = workspace.split('\n').find(l=>l.startsWith(name+' = '))
      const entry = dep?.replace(/= ("[^"]+")$/, '= { version = $1 }')
      if (!entry) throw Error('Unknown Rune dependency '+name)
      const inherited = entry.replace(/path = "[^"]+"/, 'git = "https://github.com/anomalyco/rune", rev = "'+rev+'"')
      return inherited.replace(/ \}$/,extra.replace(', default-features = false','')+' }')
    })
  write(path.join(dest,'Cargo.toml'),manifest)
  if (pkg.name === 'rune-kit-core') {
    // Kit embeds these alongside its source via include_bytes!.
    for (const name of ['ratex-math.wasm.deflate','katex-fonts.pack.deflate']) {
      write(path.join(dest,'assets/math',name),fs.readFileSync(path.join(src,'assets/math',name)))
    }
  }
  for (const name of fs.readdirSync(path.join(src,'src'),{recursive:true})) {
    const file = path.join(src,'src',name)
    if (!fs.statSync(file).isFile()) continue
    const relative = name.replaceAll('\\','/')
    let data = name.endsWith('.rs') ? read(file) : fs.readFileSync(file)
    if (relative === 'markdown/render/inline.rs') {
      // Only Markdown code spans use the larger pill radius. Preserve search and selection geometry.
      const entry = '        let e = self.select(self.wire_link_resolved(self.link_icons(e, inl, link_pills), inl, code_ranges, link_pills, highlights));'
      data = replaceOnce(data, entry, '        if inl.spans.iter().any(|s| matches!(s.2, Style::Code)) { e = e.span_radius(7.0); }\n'+entry)
    }
    if (relative === 'runtime/paint/content/icon.rs') {
      const point = '        let resting = snaps && cover.is_none()'
      const paint = read(new URL('./bloodcode-paint.rs',import.meta.url))
      data = replaceOnce(data,point,paint.trim().split('\n').map(l=>'        '+l).join('\n')+'\n'+point)
      data += '\n'+catalog()
    }
    if (relative === 'el.rs') {
      data = replaceOnce(data, 'e.vis.cold_mut().icon = Some((source, Color::WHITE));\n    e\n}',
        'e.vis.cold_mut().icon = Some((source, Color::WHITE));\n'+
        '    // Only the glyph moves. Rune keeps resting hit bounds and respects Reduce Motion.\n'+
        '    let scale = 1.0 - '+depth+';\n'+
        '    e.group_press_scale(scale).press_motion(Spring::new(0.080, 0.0), Spring::new(0.215, 0.22))\n}')
    }
    if (relative === 'el/handlers/press_drag.rs') {
      // The nearest action owns the animation. A directly clickable icon drives its own
      // feedback, even inside another button. Never group unrelated background presses.
      const group = 'self.update_press_visual_extra(|p| { p.press_group = true; p.group_press = false; });'
      data = replaceOnce(data, 'self.handlers.on_press = Some(handler);\n        if self.role.is_group()',
        'self.handlers.on_press = Some(handler);\n        '+group+'\n        if self.role.is_group()')
      data = replaceOnce(data,'let list = self.handlers.modified_presses.get_or_insert_with(Box::default);',
        group+'\n        let list = self.handlers.modified_presses.get_or_insert_with(Box::default);')
    }
    write(path.join(dest,'src',name),data)
  }
  return dest.replaceAll('\\','/')
}

function catalog() {
  const f = v => v.toFixed(6)
  const branches = shapes.map(({id,layers})=>{
    if (layers.length > 4) throw Error('Increase sprite capacity for '+id)
    const parts = layers.map(({body,x,y,angle,scale},i) =>
      '            BloodPart { icon: &crate::text::Icon { name: "bc-part-'+id+'-'+i+'", view: 24.0, body: r#"'+body+'"# }, '+
      'x: '+f(x)+', y: '+f(y)+', angle: '+f(angle*Math.PI/180)+', zoom: '+f(scale-1)+' },')
    return '        "bc-round-'+id+'" => &[\n'+parts.join('\n')+'\n        ],'
  })
  return 'const BLOODCODE_PRESS_DEPTH: f32 = '+depth+';\n'+
    "struct BloodPart { icon: &'static crate::text::Icon, x: f32, y: f32, angle: f32, zoom: f32 }\n"+
    "fn bloodcode_layers(name: &str) -> Option<&'static [BloodPart]> {\n"+
    '    Some(match name {\n'+branches.join('\n')+'\n        _ => return None,\n    })\n}\n'
}

const paint = meta.packages.find(p=>p.name==='rune-runtime-paint' && p.source===el.source)
if (!paint) throw Error('Expected the matching Rune painter')
const kit = meta.packages.find(p=>p.name==='rune-kit-core' && p.source===el.source)
if (!kit) throw Error('Expected the matching Rune Markdown renderer')
const paths = [override(el),override(paint),override(kit)]
const config = path.join(root,'cargo-motion.toml')
write(config,'paths = '+JSON.stringify(paths)+'\n')
console.log(config)
