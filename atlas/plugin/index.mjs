import {attach} from './context.mjs'
import {spawn} from 'node:child_process'
import {homedir} from 'node:os'
import {join} from 'node:path'
import {readFileSync,existsSync,mkdirSync,openSync,closeSync} from 'node:fs'
import {setTimeout as delay} from 'node:timers/promises'
import {executable} from './native.mjs'
export const name='atlas-local-plugin'
export const inject=['skills','mcpManager','workingDirectory']
export function apply(ctx){
 const home=process.env.ATLAS_HOME||join(homedir(),'.local','share','atlas')
 const patch=join(process.env.DSH_HOME||join(homedir(),'.dsh'),'cordis.patch.yml')
 const removals=[]
 let stopped=false, child
 ctx.on('dispose',()=>{stopped=true;child?.kill();for(const remove of removals)remove()})
 if(existsSync(patch)&&/serverName:\s*['"]?atlas['"]?\s*$/m.test(readFileSync(patch,'utf8')))return
 for(const id of ['atlas-review','atlas-code']){
  if(existsSync(join(home,'.disabled-'+id)))continue
  const text=readFileSync(new URL('skills/'+id+'/SKILL.md',import.meta.url),'utf8').replaceAll('\r\n','\n')
  removals.push(ctx.skills.register({name:id,source:'runtime',description:text.match(/^description: (.+)$/m)[1],content:text.split('\n---\n')[1]}))
 }
 async function ready(){
   try{
    const r=await fetch('http://127.0.0.1:'+(process.env.ATLAS_PORT||17843)+'/status',{signal:AbortSignal.timeout(1200)})
    const data=await r.json()
    return data.version&&Array.isArray(data.ready)&&existsSync(join(home,'atlas.sock'))
   }catch{return false}
 }
 async function start(){
  const bin=executable()
  if(!await ready()){
   if(stopped)return
   mkdirSync(home,{recursive:true,mode:0o700})
   closeSync(openSync(join(home,'projects.txt'),'a'))
   const run=(args)=>spawn(bin,args,{env:{...process.env,ATLAS_BUNDLE:'1'},stdio:['ignore','ignore','inherit'],windowsHide:true})
   child=run(['assets'])
   await new Promise((ok,fail)=>{child.once('error',fail);child.once('exit',code=>code===0?ok():fail(Error('Atlas assets failed')))})
   if(stopped)return
   child=run(['serve'])
   child.on('error',err=>console.error('Atlas',err))
   for(let i=0;i<240&&!stopped&&!await ready();i++)await delay(500)
  }
  if(stopped)return
  if(!await ready())throw Error('Atlas did not start. Check port and model downloads.')
  attach(ctx,bin,()=>!existsSync(join(home,'.disabled-atlas-code')))
  ctx.mcpManager.register('atlas',{transport:'stdio',command:bin,args:['mcp']})
 }
 start().catch(e=>{if(!stopped)console.error('Atlas:',e.message)})
}
