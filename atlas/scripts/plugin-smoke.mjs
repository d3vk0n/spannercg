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
const demo='function revisionExample(){\n'+Array.from({length:28},(_,i)=>'  work('+i+');').join('\n')+'\n}'
writeFileSync(join(repo,'revision.ts'),demo)
writeFileSync(join(repo,'sample.ts'),'function atlasExample(){return 42}\nfunction lookupExample0(){}\nfunction lookupExample1(){}\nfunction lookupExample2(){}\nfunction lookupExample3(){}')
if(process.argv[3])cpSync(resolve(process.argv[3]),join(home,'models'),{recursive:true})
execFileSync('tar',['xf',resolve(process.argv[2]),'-C',tmp])
const plugin=await import(pathToFileURL(join(tmp,'package/index.mjs')))
let dispose,skill,entry,preStep,onEvent,activations=0
try{
 plugin.apply({
  get:key=>key==='subagents'?{rootOf:a=>a,startActivation:async spec=>{
   activations++
   assert.equal(spec.provider,'spawn')
    assert.match(spec.prompt[0].text,/Identify (?:missing requirements|affected interfaces)/)
   return {childId:'child',result:Promise.resolve({stopReason:'completed',output:[{type:'text',text:'independent findings'}]}),dispose:async()=>{}}
  }}:undefined,
  on:(n,fn)=>{if(n==='session/event')onEvent=fn;if(n==='dispose')dispose=fn;if(n==='agent/pre-step')preStep=fn},workingDirectory:{get:()=>repo},
  skills:{register:s=>{skill=s;return ()=>{skill=null}}},
  mcpManager:{register:(name,s)=>{assert.equal(name,'atlas');entry=s;return ()=>{entry=null}}}
 })
 assert.equal(skill.name,'atlas-code')
 for(let i=0;i<1200&&!entry;i++)await delay(500)
 assert.equal(entry.transport,'stdio')
 function cli(...args){return execFileSync(entry.command,args,{encoding:'utf8'})}
 cli('init',repo)
 const result=spawnSync(entry.command,entry.args,{input:JSON.stringify({id:1,jsonrpc:'2.0',method:'tools/call',params:{name:'search_code',arguments:{root:JSON.parse(cli('status')).ready[0],q:'atlasExample'}}})+'\n',encoding:'utf8'})
 assert.match(JSON.parse(result.stdout).result.content[0].text,/atlasExample/)
 const listed=JSON.parse(spawnSync(entry.command,entry.args,{input:JSON.stringify({id:9,jsonrpc:'2.0',method:'tools/list'})+'\n',encoding:'utf8'}).stdout).result.tools.map(t=>t.name)
 for(const name of ['atlas_orchestrate','atlas_next','atlas_report','atlas_verify','atlas_resume','team_task'])assert.ok(listed.includes(name),name)
 const request={agent:{session:{id:"local-smoke"}},signal:new AbortController().signal}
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
 const origin='http://127.0.0.1:'+port
 const status=async()=>await (await fetch(origin+'/status')).json()
 const save=async experimental=>{
  const response=await fetch(origin+'/manage',{method:'POST',
   headers:{Origin:origin,'X-Atlas':'manage','Content-Type':'application/json'},
   body:JSON.stringify({op:'settings',model:'e5',profile:'balanced',experimental})})
  assert.deepEqual(await response.json(),{ok:true})
 }
 const root=(await status()).ready[0]
 function lookup(){
  const input=JSON.stringify({id:2,jsonrpc:'2.0',method:'tools/call',
   params:{name:'search_code',arguments:{root,q:'lookupExample'}}})+'\n'
  const reply=JSON.parse(execFileSync(entry.command,entry.args,{input,encoding:'utf8'}))
  return JSON.parse(reply.result.content[0].text)
 }
 const original=lookup()
 assert.ok(Array.isArray(original) && original.length>=4)
 await save(true)
 await save(undefined)
 assert.equal((await status()).settings.experimental,true)
 const {columns,rows}=lookup()
 assert.deepEqual(rows.map(row=>Object.fromEntries(columns.map((k,i)=>[k,row[i]]))),original)
 const stats=(await status()).metrics.search_code.experiment
 assert.equal(stats.changed,1)
 assert.ok(stats.before>stats.after)
 const message={type:'assistant/message',data:{
  message:{source:{kind:'model',model:'deepseek-flash'}},
  usage:{inputTokens:300,outputTokens:20,cacheReadTokens:700}}}
 const report=()=>onEvent(request.agent.session,message)
 report();report()
 onEvent(request.agent.session,{...message,data:{...message.data,message:{source:{kind:'model',model:'other'}}}})
 for(let i=0;i<50 && !(await status()).performance.experiment.usage.calls;i++)await delay(30)
 assert.deepEqual((await status()).performance.experiment.usage,{calls:1,input:300,output:20,read:700,write:0})
 await save(false)
 onEvent(request.agent.session,{...message})
 await delay(80)
 assert.equal((await status()).performance.experiment.usage.calls,1)
 assert.deepEqual(lookup(),original)
 assert.deepEqual((await status()).metrics.search_code.experiment,stats)
 await save(true)
 function readSymbol(extra={}){
  const input=JSON.stringify({id:3,jsonrpc:'2.0',method:'tools/call',
   params:{name:'get_symbol',arguments:{root,q:'revisionExample',session_id:'one',...extra}}})+'\n'
  const reply=JSON.parse(execFileSync(entry.command,entry.args,{input,encoding:'utf8'}))
  assert.equal(reply.result.isError,false,reply.result.content[0].text)
  return JSON.parse(reply.result.content[0].text)
 }
 const first=readSymbol()
 assert.equal(first.source,demo)
 const prefix='function inserted(){}\n'
 writeFileSync(join(repo,'revision.ts'),prefix+demo)
 const moved=readSymbol({known_revision:first.revision})
 assert.equal(moved.unchanged,true)
 assert.notEqual(moved.symbol.id,first.symbol.id)
 assert.equal(moved.symbol.line,2)
 assert.equal((await status()).performance.sessions.relocated,1)
 assert.equal(readSymbol({known_revision:first.revision,session_id:'two'}).source,demo)
 const updated=demo.replace('work(9)','work(900)')
 writeFileSync(join(repo,'revision.ts'),prefix+updated)
 assert.equal(readSymbol({known_revision:first.revision}).edits[0].insert[0],'  work(900);')
 assert.equal(readSymbol({force_source:true}).source,updated)
 assert.ok((await status()).performance.experiment.checks>=5)
 function tool(name,args){
  const input=JSON.stringify({id:4,jsonrpc:'2.0',method:'tools/call',params:{name,arguments:{root,...args}}})+'\n'
  const reply=JSON.parse(execFileSync(entry.command,entry.args,{input,encoding:'utf8'}))
  assert.equal(reply.result.isError,false,reply.result.content[0].text)
  return JSON.parse(reply.result.content[0].text)
 }
 function task(args){return tool('team_task',args)}
 const card=task({action:'create',size:'large',title:'Review parser','acceptance':'Valid inputs accepted'})
 assert.equal(card.role,'analyst')
 const start={action:'start',task:card.task,revision:1,owner:'Atlas'}
 const event=(type,data)=>onEvent(request.agent.session,{type,data})
 event('tool/call',{name:'mcp__atlas__team_task',callId:'c1',arguments:JSON.stringify({...start,private:'PRIVATE_ARGUMENT'})})
 assert.equal(task(start).state,'running')
 event('tool/result',{message:{toolCallId:'c1'}})
 const advised=await preStep(request,async()=>({kind:'enter',messages:[]}))
 assert.match(advised.messages[0].content[0].text,/independent findings/)
 await preStep(request,async()=>({kind:'enter',messages:[]}))
 assert.equal(activations,1)
 const board=async()=>await (await fetch(origin+'/team?'+new URLSearchParams({root}))).json()
 const data=await board()
 assert.equal(data.tasks[0].title,'Review parser')
 assert.ok(data.events.some(e=>e.actor.startsWith('Atlas analyst')&&e.state==='completed'))
 assert.ok(data.events.some(e=>e.action==='mcp__atlas__team_task'&&e.state==='completed'))
 assert.doesNotMatch(JSON.stringify(data),/PRIVATE_ARGUMENT|independent findings/)
 const passed=task({action:'pass',task:card.task,owner:'Atlas',revision:2,evidence:'Reviewed input cases'})
 assert.equal(passed.role,'architect')
 assert.equal((await board()).tasks[0].reports.length,1)
 const adopted=tool('atlas_orchestrate',{task:'Continue parser review in a shared workflow',card:card.task,title:'Parser review',budget:1200})
 assert.equal(adopted.attached,true)
 assert.equal(adopted.workflow.length,16)
 const adoptStart={workflow:adopted.workflow,action:'start',task:card.task,owner:'Atlas',revision:passed.revision}
 event('tool/call',{name:'mcp__atlas__atlas_report',callId:'c2',arguments:JSON.stringify({...adoptStart,private:'PRIVATE_ARGUMENT'})})
 assert.equal(tool('atlas_report',adoptStart).step.state,'running')
 event('tool/result',{message:{toolCallId:'c2'}})
 const secondAdvisory=await preStep(request,async()=>({kind:'enter',messages:[]}))
 assert.match(secondAdvisory.messages[0].content[0].text,/independent findings/)
 await preStep(request,async()=>({kind:'enter',messages:[]}))
 assert.equal(activations,2)
 assert.ok((await board()).workflows.some(w=>w.id===adopted.workflow))
 assert.ok((await (await fetch(origin+'/team?root=missing')).json()).error)
 const routePrompt=(client,prompt,params={})=>execFileSync(entry.command,['prompt-hook',client],{
  input:JSON.stringify({hook_event_name:'UserPromptSubmit',session_id:'smoke-'+client,turn_id:'t1',cwd:root,prompt,...params}),encoding:'utf8'}).trim()
 for(const client of ['codex','claude']){
  for(const prompt of ['Hello','Объясни что здесь происходит','Почини баг, но не запускай команду','Fix typo']){
   assert.equal(routePrompt(client,prompt),'')
  }
  assert.equal(routePrompt(client,'Fix bug',{agent_id:'child'}),'')
  assert.equal(routePrompt(client,'Fix bug',{permission_mode:'plan'}),'')
  for(const hook_event_name of ['SubagentStart','SubagentStop']){
   const payload={hook_event_name,agent_id:'private-agent-id',agent_type:'reviewer'}
   assert.deepEqual(JSON.parse(routePrompt(client,'',payload)),{})
   const latest=(await board()).events[0]
   assert.equal(latest.action,'reviewer')
   assert.equal(latest.state,hook_event_name==='SubagentStart'?'running':'completed')
   assert.doesNotMatch(latest.actor,/private-agent-id/)
  }
  assert.equal(routePrompt(client,'Fix bug',{cwd:tmp}),'')
  const prompt='Implement authentication for PRIVATE_SECRET'
  const output=routePrompt(client,prompt)
  const {hookSpecificOutput:hook}=JSON.parse(output)
  assert.equal(hook.hookEventName,'UserPromptSubmit')
  assert.match(hook.additionalContext,/large, analyst, revision 1/)
  assert.equal(routePrompt(client,prompt),output)
  const taskId=hook.additionalContext.match(/team_task ([a-f0-9]{16})/)[1]
  assert.equal(task({action:'start',task:taskId,owner:client,revision:1,title:'Auth',acceptance:'Tests'}).title,'Auth')
 }
 const userChange=async()=>({kind:'enter',messages:[{source:{kind:'user'},id:'m1',content:[{type:'text',text:'Добавь новый фильтр PRIVATE_SECRET'}]}]})
 const routed=await preStep(request,userChange)
 assert.match(routed.messages[1].content[0].text,/normal, architect/)
 await preStep(request,userChange)
 assert.equal((await board()).tasks.length,4)
 assert.doesNotMatch(JSON.stringify(await board()),/PRIVATE_SECRET|smoke-codex|smoke-claude/)
 const child=await preStep({agent:{session:{id:'child',header:{parentSession:'other'}}},signal:request.signal},userChange)
 assert.doesNotMatch(JSON.stringify(child.messages.slice(1)),/Atlas routed/)
 const viaCli=JSON.parse(execFileSync(entry.command,['team'],{cwd:repo,input:JSON.stringify({action:'list'}),encoding:'utf8'}))
 assert.equal(viaCli.length,4)
 assert.notEqual(spawnSync(entry.command,['team'],{cwd:repo,input:JSON.stringify({action:'list',root:'other'})}).status,0)
 const disabled=await fetch(origin+'/manage',{method:'POST',headers:{Origin:origin,'X-Atlas':'manage','Content-Type':'application/json'},body:JSON.stringify({op:'settings',team:false,model:'e5'})})
 assert.equal((await disabled.json()).ok,true)
 assert.equal(routePrompt('codex','Implement dashboard'),'')
 assert.doesNotMatch(JSON.stringify((await preStep(request,userChange)).messages.slice(1)),/Atlas routed/)
 assert.equal((await board()).tasks.length,4)
 // The panel switch removes every agent-facing capability and restores it live.
 const binary=entry.command
 const rpc=message=>JSON.parse(spawnSync(binary,['mcp'],{input:JSON.stringify(message)+'\n',encoding:'utf8'}).stdout)
 const hook=client=>prompt=>execFileSync(binary,['prompt-hook',client],{input:JSON.stringify({hook_event_name:'UserPromptSubmit',session_id:'smoke-'+client,turn_id:'switch',cwd:root,prompt}),encoding:'utf8'}).trim()
 const switchAtlas=enable=>fetch(origin+'/manage',{method:'POST',headers:{Origin:origin,'X-Atlas':'manage','Content-Type':'application/json'},body:JSON.stringify({op:'atlas',enable})}).then(r=>r.json())
 const put=body=>fetch(origin+'/manage',{method:'POST',headers:{Origin:origin,'X-Atlas':'manage','Content-Type':'application/json'},body:JSON.stringify(body)}).then(r=>r.json())
 assert.equal((await put({op:'settings',team:true,model:'e5'})).ok,true)
 assert.equal((await status()).enabled,true)
 assert.match(hook('codex')('Implement export filters'),/hookSpecificOutput/)
 assert.equal((await switchAtlas(false)).ok,true)
 assert.equal((await status()).enabled,false)
 for(let i=0;i<80&&(entry||skill);i++)await delay(200)
 assert.equal(entry,null);assert.equal(skill,null)
 assert.deepEqual(rpc({id:11,jsonrpc:'2.0',method:'tools/list'}).result.tools,[])
 assert.match(rpc({id:12,jsonrpc:'2.0',method:'initialize',params:{protocolVersion:'2025-06-18',clientInfo:{name:'smoke',version:'1'},capabilities:{}}}).result.instructions,/switched off/)
 const refusal=rpc({id:13,jsonrpc:'2.0',method:'tools/call',params:{name:'search_code',arguments:{root,q:'lookupExample'}}}).result
 assert.equal(refusal.isError,true)
 assert.match(refusal.content[0].text,/switched off/)
 const ask=()=>({kind:'accept',messages:[{source:{kind:'user'},content:[{type:'text',text:'Where is the example function defined?'}]}]})
 assert.equal((await preStep(request,ask)).messages.length,1)
 assert.equal(hook('codex')('Implement import filters'),'')
 assert.equal((await switchAtlas(true)).ok,true)
 for(let i=0;i<80&&(!entry||!skill);i++)await delay(200)
 assert.equal(entry.command,binary)
 assert.ok(rpc({id:14,jsonrpc:'2.0',method:'tools/list'}).result.tools.map(t=>t.name).includes('get_task_context'))
 assert.equal((await preStep(request,ask)).messages.length,2)
 assert.ok((tool('search_code',{q:'lookupExample'}).rows??[]).length>=4)
 assert.match(hook('codex')('Implement sync filters'),/hookSpecificOutput/)
 cli('doctor')
 cli('remove',repo)
 assert.equal(JSON.parse(cli('status')).ready.length,0)
 console.log('Bundle smoke test passed')
}finally{
 dispose?.();await delay(800);rmSync(tmp,{recursive:true,force:true})
}
