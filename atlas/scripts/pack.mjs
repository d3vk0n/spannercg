import {copyFileSync,mkdirSync,readFileSync,writeFileSync,readdirSync,cpSync,mkdtempSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join,resolve} from 'node:path'
import {createHash} from 'node:crypto'
import {execFileSync} from 'node:child_process'
const directory=mkdtempSync(join(tmpdir(),'atlas-pack-')),dest=resolve('dist')
mkdirSync(dest,{recursive:true})
cpSync('plugin',directory,{recursive:true})
const output=join(directory,'bin')
mkdirSync(output)
const ext=process.platform==='win32'?'.exe':''
if(process.argv[2])cpSync(process.argv[2],output,{recursive:true})
else copyFileSync('target/release/atlas-local'+ext,join(output,process.platform+'-'+process.arch+ext))
const checks={}
for(const file of readdirSync(output)){
 if(!/^(darwin|linux|win32)-(arm64|x64)(\.exe)?$/.test(file))throw Error(file)
 checks[file]=createHash('sha256').update(readFileSync(join(output,file))).digest('hex')
}
if(!Object.keys(checks).length)throw Error('No binaries')
writeFileSync(join(directory,'checksums.json'),JSON.stringify(checks))
execFileSync('npm',['pack','--ignore-scripts','--pack-destination',dest],{cwd:directory,stdio:'inherit',shell:process.platform==='win32'})
