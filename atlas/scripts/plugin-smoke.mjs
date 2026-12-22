import {mkdtempSync,writeFileSync,mkdirSync,rmSync,readFileSync,cpSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join,resolve} from 'node:path'
import {pathToFileURL} from 'node:url'
import {spawnSync,execFileSync} from 'node:child_process'
import {setTimeout as delay} from 'node:timers/promises'
import assert from 'node:assert/strict'
import {createServer} from 'node:net'
const tmp=mkdtempSync(join(tmpdir(),'atlas-bundle-'))
const server=createServer()
await new Promise(r=>server.listen(0,'127.0.0.1',r))
const port=String(server.address().port)
await new Promise(r=>server.close(r))
const home=join(tmp,'atlas'),repo=join(tmp,'repo')
Object.assign(process.env,{ATLAS_HOME:home,DSH_HOME:join(tmp,'dsh'),ATLAS_PORT:port,ATLAS_PORTABLE:'1'})
mkdirSync(home);mkdirSync(repo)
execFileSync('git',['init','-q',repo])
writeFileSync(join(repo,'sample.ts'),'function atlasExample(){return 42}')
if(process.argv[3])cpSync(resolve(process.argv[3]),join(home,'models'),{recursive:true})
execFileSync('tar',['xf',resolve(process.argv[2]),'-C',tmp])
const plugin=await import(pathToFileURL(join(tmp,'package/index.mjs')))
let dispose,skill,entry,preStep
try{
 plugin.apply({
  on:(n,fn)=>{if(n==='dispose')dispose=fn;if(n==='agent/pre-step')preStep=fn},workingDirectory:{get:()=>repo},
  skills:{register:s=>{skill=s;return ()=>{skill=null}}},
  mcpManager:{register:(name,s)=>{assert.equal(name,'atlas');entry=s}}
 })
 assert.equal(skill.name,'atlas-code')
 for(let i=0;i<1200&&!entry;i++)await delay(500)
 assert.equal(entry.transport,'stdio')
 function cli(...args){return execFileSync(entry.command,args,{encoding:'utf8'})}
 cli('init',repo)
 const result=spawnSync(entry.command,entry.args,{input:JSON.stringify({id:1,jsonrpc:'2.0',method:'tools/call',params:{name:'search_code',arguments:{root:JSON.parse(cli('status')).ready[0],q:'atlasExample'}}})+'\n',encoding:'utf8'})
 assert.match(JSON.parse(result.stdout).result.content[0].text,/atlasExample/)
 const request={agent:{session:{}},signal:new AbortController().signal}
 const decision=await preStep(request,async()=>({kind:'accept',messages:[{source:{kind:'user'},content:[{type:'text',text:'Where is the example function defined?'}]}]}))
 assert.equal(decision.messages.length,2)
 assert.match(decision.messages[1].content[0].text,/atlasExample/)
 assert.doesNotMatch(decision.messages[1].content[0].text,/return 42/)
 const visible=await preStep(request,async()=>decision)
 assert.equal(visible.messages.length,2)
 const next=async()=>({...decision,messages:decision.messages.slice(0,1)})
 const cancelled=await preStep({...request,signal:AbortSignal.abort()},next)
 assert.equal(cancelled.messages.length,1)
 const batch=await Promise.all(Array.from({length:4},()=>preStep(request,next)))
 for(const item of batch)assert.match(item.messages[1].content[0].text,/atlasExample/)
 assert.equal(new Set(batch.map(item=>item.messages[1].id)).size,4)
 const empty=await preStep(request,async()=>({kind:'accept',messages:[]}))
 assert.equal(empty.messages.length,0)
 cli('doctor')
 cli('remove',repo)
 assert.equal(JSON.parse(cli('status')).ready.length,0)
 console.log('Bundle smoke test passed')
}finally{
 dispose?.();await delay(800);rmSync(tmp,{recursive:true,force:true})
}
