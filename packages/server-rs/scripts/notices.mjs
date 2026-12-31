// Generate notices for the selected Windows platform, including build dependencies.
import fs from 'node:fs'
import path from 'node:path'
import {execFileSync} from 'node:child_process'
const [out]=process.argv.slice(2)
if(!out)throw Error('Specify the destination for SERVER-NOTICES.md')
const graph=JSON.parse(execFileSync('cargo',['metadata','--format-version','1','--filter-platform','x86_64-pc-windows-msvc','--locked','--offline'],{encoding:'utf8',maxBuffer:16*1024*1024,windowsHide:true}))
const packages=graph.packages.filter(p=>p.name!=='bloodcode-server').sort((a,b)=>a.name.localeCompare(b.name)||a.version.localeCompare(b.version))
const lines=['# Rust server dependencies','',packages.length+' packages in the Windows Cargo dependency graph, including build dependencies. See THIRD_PARTY_NOTICES.md for the desktop.','']
for(const pkg of packages){
  const folder=path.dirname(pkg.manifest_path)
  const files=new Set(fs.readdirSync(folder,{withFileTypes:true}).filter(f=>f.isFile()&&/^(COPYING|LICEN[CS]E|NOTICE|UNLICENSE)(?:[.\-_]|$)/i.test(f.name)).map(f=>path.join(folder,f.name)))
  if(pkg.license_file)files.add(path.resolve(folder,pkg.license_file))
  lines.push('## '+pkg.name+' '+pkg.version,'',pkg.license??'See license file','',pkg.repository??('https://crates.io/crates/'+pkg.name+'/'+pkg.version),'')
  for(const file of files)if(fs.existsSync(file))lines.push('### '+path.basename(file),'',fs.readFileSync(file,'utf8').trim(),'')
}
fs.writeFileSync(out,lines.join('\n'))
console.log('Notices',packages.length)
