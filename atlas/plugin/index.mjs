import {access} from 'node:fs/promises'
import {attach} from './context.mjs'
import {spawn} from 'node:child_process'
import {homedir} from 'node:os'
import {join} from 'node:path'
import {readFileSync,existsSync} from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'
import {executable} from './native.mjs'
export const name='atlas-local-plugin'
export const inject=['skills','mcpManager','workingDirectory']
const SKILLS=['atlas-review','atlas-code']
const POLL=2000
export function apply(ctx){
 const home=process.env.ATLAS_HOME||join(homedir(),'.local','share','atlas')
 const patch=join(process.env.DSH_HOME||join(homedir(),'.dsh'),'cordis.patch.yml')
 if(existsSync(patch)&&/serverName:\s*['"]?atlas['"]?\s*$/m.test(readFileSync(patch,'utf8')))return
 let stopped=false,child,bin,service=false,mcp,queue=Promise.resolve()
 const live=new Map()
 // The panel owns the switch and the service and this plugin read the same marker files.
 const flag=id=>join(home,'.disabled-'+id)
 const blocked=id=>existsSync(flag(id))
 const off=id=>access(flag(id)).then(()=>true,()=>false)
 const active=async()=>!(await off('atlas'))&&!(await off('atlas-code'))
 const body=id=>readFileSync(new URL('skills/'+id+'/SKILL.md',import.meta.url),'utf8').replaceAll('\r\n','\n')
 const add=id=>{
  if(live.has(id)||blocked(id))return
  const text=body(id)
  live.set(id,ctx.skills.register({name:id,source:'runtime',description:text.match(/^description: (.+)$/m)[1],content:text.split('\n---\n')[1]})??(()=>{}))
 }
 function detach(){
  const removals=[...live.values()]
  live.clear()
  for(const remove of removals)remove()
  if(mcp){const remove=mcp;mcp=null;remove()}
 }
 async function sync(){
  if(stopped||blocked('atlas'))return detach()
  for(const id of SKILLS){
   if(await off(id)){
    const remove=live.get(id)
    if(remove){live.delete(id);remove()}
    continue
   }
   add(id)
  }
  if(service&&!mcp)mcp=ctx.mcpManager.register('atlas',{transport:'stdio',command:bin,args:['mcp']})??(()=>{})
 }
 // Registered while applying so Harness sees the skills in the same turn.
 if(!blocked('atlas'))for(const id of SKILLS)add(id)
 // Ordered, never overlapping: the panel can be switched at any moment.
 const poll=()=>{queue=queue.then(sync,detach).catch(()=>{})}
 const timer=setInterval(poll,POLL)
 timer.unref?.()
 ctx.on('dispose',()=>{stopped=true;clearInterval(timer);child?.kill();detach()})
 async function ready(){
   try{
    const r=await fetch('http://127.0.0.1:'+(process.env.ATLAS_PORT||17843)+'/health',{signal:AbortSignal.timeout(1200)})
    const data=await r.json()
    return data.service==='atlas'&&existsSync(join(home,'atlas.sock'))
   }catch{return false}
 }
 async function start(){
  bin=await executable()
  if(!await ready()){
   if(stopped)return
   child=spawn(bin,['bundle'],{env:{...process.env,ATLAS_BUNDLE:'1'},stdio:['ignore','ignore','inherit'],windowsHide:true})
   let failure
   child.once('error',err=>{failure=err})
   while(!stopped&&!await ready()){
    if(failure)throw failure
    if(child.exitCode!==null||child.signalCode)throw Error('Atlas stopped during startup')
    await delay(500)
   }
  }
  if(stopped)return
  if(!await ready())throw Error('Atlas did not start. Check port and model downloads.')
  attach(ctx,bin,active,home)
  service=true
  poll()
 }
 poll()
 start().catch(e=>{if(!stopped)console.error('Atlas:',e.message)})
}
