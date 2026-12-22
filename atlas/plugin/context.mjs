// Harness owns the event and message objects. Atlas owns lookup and formatting.
import {createConnection} from 'node:net'
import {randomUUID} from 'node:crypto'
import {access,readFile} from 'node:fs/promises'
import {dirname,join} from 'node:path'
export const name='atlas-local-context'
export const inject=['workingDirectory']
const active=new WeakSet()

async function localQuery(home,cwd,q,signal){
 const endpoint=join(home,'atlas.sock')
 let options={path:endpoint},prefix=''
 if(process.platform==='win32'){
  const key=await readFile(endpoint,'utf8')
  if(!/^\d{5}[a-f0-9]{64}$/.test(key))return
  options={host:'127.0.0.1',port:Number(key.slice(0,5))}
  prefix=key.slice(5)+'\n'
 }
 if(signal?.aborted)return
 return new Promise(resolve=>{
  const socket=createConnection(options)
  let data=''
  const stop=()=>{socket.destroy();resolve(null)}
  const timer=setTimeout(stop,1800)
  signal?.addEventListener('abort',stop,{once:true})
  socket.setEncoding('utf8')
  socket.on('error',stop)
  socket.on('data',chunk=>{data+=chunk;if(data.length>4096)stop()})
  socket.on('end',()=>resolve(data))
  socket.on('close',()=>{clearTimeout(timer);signal?.removeEventListener('abort',stop);resolve(null)})
  socket.write(prefix+JSON.stringify({method:'atlas/context',params:{cwd,q}})+'\n')
 })
}

export function attach(ctx,command,enabled=()=>true,home=process.env.ATLAS_HOME||dirname(command)){
 if(active.has(ctx))return
 active.add(ctx)
 ctx.on('agent/pre-step',async({agent,signal},next)=>{
  const decision=await next()
  try{
   if(decision.kind==='reject'||signal?.aborted||!agent?.session)return decision
   const user=decision.messages.findLast(m=>m.source?.kind==='user')
   if(!user||ctx.workingDirectory.host?.(agent.session)||!await enabled())return decision
   const text=user.content?.filter(x=>x.type==='text').map(x=>x.text).join(' ').trim()
   if(!text)return decision
   const note=await localQuery(home,ctx.workingDirectory.get(agent.session),text.slice(0,2000),signal)
   if(!note||signal?.aborted||!note.startsWith('Atlas local matches '))return decision
   // The visible message list is authoritative, also after compaction.
   if(decision.messages.some(m=>m.source?.kind==='atlas-local-context'&&m.content?.some(x=>x.type==='text'&&x.text===note)))return decision
   const extra=Object.freeze({role:'user',id:randomUUID(),source:{kind:'atlas-local-context',form:'snapshot',sections:[{name:'atlas-local-context',text:note}]},content:[{type:'text',text:note}]})
   return {...decision,messages:decision.messages.concat(extra)}
  }catch{return decision}
 },{prepend:true})
}
export function apply(ctx,config){
 if(config?.command&&config?.skill)attach(ctx,config.command,()=>access(config.skill).then(()=>true,()=>false),dirname(config.command))
}
