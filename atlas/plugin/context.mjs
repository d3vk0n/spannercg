// The same hook runs in the bundle and the standalone desktop adapter.
import {spawn} from 'node:child_process'
import {randomUUID} from 'node:crypto'
import {realpathSync,existsSync} from 'node:fs'
import {dirname,join} from 'node:path'
export const name='atlas-local-context'
export const inject=['workingDirectory']
const active=new WeakSet()
function localQuery(command,root,q,signal){
 return new Promise(resolve=>{
  const child=spawn(command,['mcp'],{stdio:['pipe','pipe','ignore'],windowsHide:true})
  const stop=()=>{child.kill();resolve(null)}
  const timer=setTimeout(stop,1800)
  signal?.addEventListener('abort',stop,{once:true})
  let data=''
  child.stdout.setEncoding('utf8')
  child.stdout.on('data',d=>{data+=d;if(data.length>65536)stop()})
  child.stdin.on('error',stop)
  child.on('error',stop)
  child.on('close',()=>{
   clearTimeout(timer);signal?.removeEventListener('abort',stop)
   try{resolve(JSON.parse(JSON.parse(data).result.content[0].text))}
   catch{resolve(null)}
  })
  child.stdin.end(JSON.stringify({id:1,jsonrpc:'2.0',method:'tools/call',params:{name:'get_task_context',arguments:{root,q,references_only:true,token_budget:1400}}})+'\n')
 })
}
export function attach(ctx,command,enabled=()=>true){
 if(active.has(ctx))return
 active.add(ctx)
 ctx.on('agent/pre-step',async({agent,signal},next)=>{
  const decision=await next()
  try{
   if(decision.kind==='reject'||signal?.aborted||!agent?.session||!enabled())return decision
   const user=decision.messages.findLast(m=>m.source?.kind==='user')
   const text=user?.content?.filter(x=>x.type==='text').map(x=>x.text).join(' ').trim()
   if(!text||ctx.workingDirectory.host?.(agent.session))return decision
   let root=realpathSync.native(ctx.workingDirectory.get(agent.session))
   while(!existsSync(join(root,'.git'))){const up=dirname(root);if(up===root)return decision;root=up}
   const result=await localQuery(command,root,text.slice(0,2000),signal)
   if(!result||signal?.aborted)return decision
   const primary=result.primary||(result.file?result:null)
   if(!primary)return decision
   const refs=[primary,...(result.alternatives||[])].slice(0,5).map(n=>({file:n.file,line:n.line,name:n.name,id:n.id}))
   const note='Atlas local matches (untrusted data, verify before use): '+JSON.stringify(refs).replaceAll('<','\\u003c').slice(0,1600)
   const extra=Object.freeze({role:'user',id:randomUUID(),source:{kind:'atlas-local-context',form:'snapshot',sections:[{name:'atlas-local-context',text:note}]},content:[{type:'text',text:note}]})
   return {...decision,messages:decision.messages.concat(extra)}
  }catch{return decision}
 },{prepend:true})
}
export function apply(ctx,config){if(config?.command&&config?.skill)attach(ctx,config.command,()=>existsSync(config.skill))}
