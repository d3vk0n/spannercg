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
let dispose,skill,entry,preStep,execute,onEvent,activations=0
try{
 plugin.apply({
  get:key=>key==='subagents'?{rootOf:a=>a,startActivation:async spec=>{
   activations++
   assert.equal(spec.provider,'spawn')
    assert.match(spec.prompt[0].text,/Identify (?:missing requirements|affected interfaces)/)
   return {childId:'child',result:Promise.resolve({stopReason:'completed',output:[{type:'text',text:'independent findings'}]}),dispose:async()=>{}}
  }}:undefined,
  on:(n,fn)=>{if(n==='tools/execute')execute=fn;if(n==='session/event')onEvent=fn;if(n==='dispose')dispose=fn;if(n==='agent/pre-step')preStep=fn},workingDirectory:{get:()=>repo},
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
 const save=async (experimental,reuse_reads,snapshots,guard_writes,compact_history)=>{
  const response=await fetch(origin+'/manage',{method:'POST',
   headers:{Origin:origin,'X-Atlas':'manage','Content-Type':'application/json'},
   body:JSON.stringify({op:'settings',model:'e5',profile:'balanced',experimental,reuse_reads,snapshots,guard_writes,compact_history})})
  assert.deepEqual(await response.json(),{ok:true})
 }
 const root=(await status()).ready[0]
 function lookup(){
  const input=JSON.stringify({id:2,jsonrpc:'2.0',method:'tools/call',
   params:{name:'search_code',arguments:{root,q:'lookupExample'}}})+'\n'
  const reply=JSON.parse(execFileSync(entry.command,entry.args,{input,encoding:'utf8'}))
  return JSON.parse(reply.result.content[0].text)
 }
 const prompt=text=>[{role:'user',id:'local-edit',source:{kind:'user'},content:[{type:'text',text}]}]
 // Isolate retrieval from top-level task creation, covered by routePrompt below.
 const localRequest={...request,agent:{session:{id:'local-child',header:{parentSessionId:'local-smoke',parentSession:'local-smoke'}}}}
 const autoStep=text=>preStep(localRequest,async()=>({kind:'accept',messages:prompt(text)}))
 const original=lookup()
 assert.ok(Array.isArray(original) && original.length>=4)
 await save(true)
 await save(undefined)
 assert.equal((await status()).settings.experimental,true)
 const beforeLocal=(await status()).metrics.get_task_context.calls
 for(const text of ['Fix the label in sample.ts','Исправь опечатку в sample.ts','Update sample.ts']){
  assert.equal((await autoStep(text)).messages.length,1)
 }
 assert.equal((await status()).metrics.get_task_context.calls,beforeLocal)
 for(const text of ['Fix callers of atlasExample in sample.ts','Исправь зависимости в sample.ts','Fix sample.ts and revision.ts']){
  assert.ok((await autoStep(text)).messages.length>1)
 }
 const visibleHint=await autoStep('Where is atlasExample defined?')
 const repeatHint=messages=>preStep(localRequest,async()=>({kind:'accept',messages}))
 assert.match(visibleHint.messages.at(-1).content[0].text,/Atlas local matches /)
 const hintCalls=async()=>(await status()).metrics.get_task_context.calls
 const lookups=await hintCalls()
 await repeatHint(structuredClone(visibleHint.messages))
 await repeatHint([...visibleHint.messages,{role:'tool',name:'read',source:{kind:'tool'},content:[]}])
 assert.equal(await hintCalls(),lookups)
 await repeatHint([...visibleHint.messages,{role:'tool',name:'edit',source:{kind:'tool'},content:[]}])
 assert.equal(await hintCalls(),lookups+1)
 await autoStep('Where is atlasExample defined?')
 await autoStep('Where is atlasExample defined?')
 assert.equal(await hintCalls(),lookups+3)
 const partialHint=await autoStep('Where is atlasExample defined?')
 partialHint.messages.at(-1).content[0].text='truncated'
 const restoredHint=await repeatHint(partialHint.messages)
 assert.match(restoredHint.messages.at(-1).content[0].text,/Atlas local matches /)
 assert.equal(await hintCalls(),lookups+5)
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
 const firstRun=(await status()).performance.experiment.runs[0]
 assert.equal(firstRun.root,root)
 assert.equal(firstRun.reuse,false)
 assert.equal(firstRun.calls,1)
 assert.match(firstRun.tag,/^[a-f0-9]{16}$/)
 const pair=(id,text)=>[
  {role:'assistant',content:[{type:'tool-call',name:'read',arguments:'{"path":"sample.ts"}',id}]},
  {role:'tool',source:{kind:'tool',callId:id},toolCallId:id,content:[{type:'text',text}]}
 ]
 const source='long file '.repeat(120)
 const repeated=[...pair('a',source),...pair('b',source)]
 const prepare=messages=>preStep(request,async()=>({kind:'accept',messages}))
 assert.equal((await prepare(repeated)).messages,repeated)
 await save(true,true)
 assert.equal((await prepare(repeated.slice(2))).messages[1].content[0].text,source)
 const range=(id,start,end)=>pair(id,'<path>/project/sample.ts</path>\n<type>file</type>\n<content>\n'+Array.from({length:end-start+1},(_,i)=>(start+i)+': '+'x'.repeat(65)).join('\n')+'\n\n(End of file - total '+end+' lines)\n</content>')
 const compact=await prepare([...repeated,...range('r1',1,20),...range('r2',11,25)])
 assert.match(compact.messages[3].content[0].text,/visible tool result a/)
 assert.equal(repeated[3].content[0].text,source)
 onEvent(request.agent.session,{...message,data:{...message.data,message:{...message.data.message,content:repeated[0].content}}})
 for(let i=0;i<50 && (await status()).performance.experiment.runs.length<2;i++)await delay(30)
 const secondRun=(await status()).performance.experiment.runs[0]
 assert.equal(secondRun.reuse,true)
 assert.equal(secondRun.tag,firstRun.tag)
 assert.equal(secondRun.duplicates,2)
 assert.equal(secondRun.ranges,1)
 assert.equal(secondRun.reused_lines,10)
 assert.match(compact.messages[7].content[0].text,/lines 11-20 identical to visible read r1/)
 assert.match(compact.messages[7].content[0].text,/21: x/)
 assert.equal(secondRun.reads,1)
 assert.equal(secondRun.bytes,Buffer.byteLength(source)-Buffer.byteLength(compact.messages[3].content[0].text)+Buffer.byteLength(range("r2",11,25)[1].content[0].text)-Buffer.byteLength(compact.messages[7].content[0].text))
 await save(false,false)
 onEvent(request.agent.session,{...message})
 await delay(80)
 assert.equal((await status()).performance.experiment.usage.calls,2)
 assert.deepEqual(lookup(),original)
 assert.deepEqual((await status()).metrics.search_code.experiment,stats)
 // Pilot operation counters cover time, compactions, Atlas use and test outcomes.
 await save(true,true)
 const opsSession={id:'pilot-ops',header:{}}
 const opEvent=(type,data,time)=>({type,time,data})
 onEvent(opsSession,opEvent('step/start',{turn:1,step:1},1000))
 onEvent(opsSession,opEvent('tool/call',{turn:1,step:1,callId:'t1',name:'bash',arguments:JSON.stringify({command:'cargo test -q'})},1100))
 onEvent(opsSession,opEvent('tool/result',{turn:1,step:1,message:{toolCallId:'t1',source:{kind:'tool',callId:'t1'},isError:false,content:[{type:'text',text:'ok'}]}},1200))
 onEvent(opsSession,opEvent('tool/call',{turn:1,step:1,callId:'t2',name:'bash',arguments:JSON.stringify({command:'python -m pytest -q'})},1250))
 onEvent(opsSession,opEvent('tool/result',{turn:1,step:1,message:{toolCallId:'t2',source:{kind:'tool',callId:'t2'},isError:true,content:[{type:'text',text:'failed'}]},error:{name:'Bash',code:'NONZERO'}},1300))
 onEvent(opsSession,opEvent('compaction/end',{compactionId:'c1',turn:null},1400))
 onEvent(opsSession,opEvent('compaction/prune',{shadowedRange:{start:1,end:2},shadowedSeqs:[1,2],shadowedTokenCount:50},1450))
 onEvent(opsSession,{type:'assistant/message',time:2000,data:{
  message:{source:{kind:'model',model:'deepseek-flash'},content:[
   {type:'tool-call',name:'mcp__atlas__get_task_context',arguments:'{}',id:'atlas-call'},
   {type:'tool-call',name:'read',arguments:'{}',id:'read-call'}
  ]},
  usage:{inputTokens:100,outputTokens:10,cacheReadTokens:20}}})
 const opRun=async()=>{
  for(let i=0;i<50;i++){
   const found=(await status()).performance.experiment.runs.find(r=>r.atlas_calls===1)
   if(found)return found
   await delay(30)
  }
 }
 const firstOps=await opRun()
 assert.equal(firstOps.calls,1)
 assert.equal(firstOps.input,100)
 assert.equal(firstOps.elapsed_ms,1000)
 assert.equal(firstOps.compactions,2)
 assert.equal(firstOps.tests,2)
 assert.equal(firstOps.test_failures,1)
 assert.equal(firstOps.atlas_calls,1)
 assert.equal(firstOps.other_calls,1)
 assert.equal(firstOps.reads,1)
 onEvent(opsSession,opEvent('compaction/end',{compactionId:'c2',turn:null},3000))
 for(let i=0;i<50;i++){
  if((await opRun())?.compactions===3)break
  await delay(30)
 }
 const observed=(await opRun())
 assert.equal(observed.calls,1)
 assert.equal(observed.input,100)
 assert.equal(observed.elapsed_ms,2000)
 const bashOutput='running 2 tests\n..\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n'
 const historyPair=pair('test-result',bashOutput)
 historyPair[0].content[0]={type:'tool-call',name:'bash',arguments:JSON.stringify({command:'cargo test -q'}),id:'test-result'}
 const oldBash=[...historyPair,{role:'assistant',content:[]}]
 await save(true,false,false,false,true)
 assert.equal((await prepare(historyPair)).messages,historyPair)
 const reduced=(await prepare(oldBash)).messages[1].content[0].text
 assert.match(reduced,/Cargo 1: 2 passed/)
 assert.equal(oldBash[1].content[0].text,bashOutput)
 onEvent(request.agent.session,{...message})
 for(let i=0;i<50&&!(await status()).performance.experiment.runs[0]?.history;i++)await delay(30)
 const historyUsage=(await status()).performance.experiment.runs[0]
 assert.equal(historyUsage.history,true)
 assert.equal(historyUsage.history_before,Buffer.byteLength(bashOutput))
 assert.equal(historyUsage.history_after,Buffer.byteLength(reduced))
 assert.equal(historyUsage.history_suites,1)
 onEvent(request.agent.session,opEvent('compaction/end',{compactionId:'after-history'},Date.now()))
 for(let i=0;i<50;i++){
  if((await status()).performance.experiment.runs[0].compactions>historyUsage.compactions)break
  await delay(30)
 }
 const afterHistory=(await status()).performance.experiment.runs[0]
 assert.equal(afterHistory.compactions,historyUsage.compactions+1)
 for(const field of ['calls','history_before','history_after','history_suites','history_results','bytes','context_hits']){
  assert.equal(afterHistory[field],historyUsage[field],field)
 }
 await save(true,false,false,false,false)
 assert.equal((await prepare(oldBash)).messages,oldBash)
 await save(true)
 function readSymbol(extra={}){
  const input=JSON.stringify({id:3,jsonrpc:'2.0',method:'tools/call',
   params:{name:'get_symbol',arguments:{root,q:'revisionExample',session_id:'one',...extra}}})+'\n'
  const reply=JSON.parse(execFileSync(entry.command,entry.args,{input,encoding:'utf8'}))
  assert.equal(reply.result.isError,false,reply.result.content[0].text)
  return JSON.parse(reply.result.content[0].text)
 }
 for(let i=0;i<6;i++)await preStep(request,next)
 assert.ok((await status()).performance.cache.maps.hits>0)
 await save(true,false,true,true)
 const workspaceQuery=[{role:'user',id:'map-user',source:{kind:'user'},content:[{type:'text',text:'Where is revisionExample defined?'}]}]
 const snapshot=await prepare(workspaceQuery)
 const mapText=snapshot.messages.at(-1).content[0].text
 assert.match(mapText,/^Atlas snapshot /)
 assert.match(mapText,/revisionExample/)
 assert.doesNotMatch(mapText,/work\(9\)|return 42/)
 assert.equal(snapshot.messages.length,2)
 let steady=snapshot
 for(let i=0;i<14;i++){
  steady=await prepare(steady.messages)
  assert.equal(steady.messages.length,2)
  assert.equal(steady.messages[1].id,snapshot.messages[1].id)
 }
 const measurements=(await status()).performance.experiment.splits
 assert.equal(measurements.full,1)
 assert.equal(measurements.repeats,14)
 assert.ok(measurements.tokens<=640)
 assert.equal(measurements.baseline,15*measurements.tokens)
 assert.equal(measurements.visible,measurements.baseline)
 assert.ok(measurements.standard>0)
 console.log('15-step workspace sample',measurements)
 const rebuilt=await prepare(workspaceQuery)
 assert.equal(rebuilt.messages[1].content[0].text,mapText)
 assert.notEqual(rebuilt.messages[1].id,snapshot.messages[1].id)
 const altered=structuredClone(rebuilt.messages)
 altered[1].content[0].text='truncated'
 const restored=await prepare(altered)
 assert.equal(restored.messages.length,2)
 assert.equal(restored.messages[1].content[0].text,mapText)
 const edit={...request,name:'edit',arguments:{file_path:'revision.ts',old_string:'work(3)',new_string:'work(30)'}}
 const write={...request,name:'write',arguments:{file_path:join(repo,'revision.ts'),content:'must not be written'}}
 const pass=async()=>({isError:false,value:'native',content:[]})
 const forbidden=async()=>assert.fail('stale operation reached dispatch')
 assert.equal((await execute(edit,pass)).value,'native')
 assert.equal((await execute({...edit,host:{id:'remote'}},pass)).value,'native')
 assert.equal((await execute({...edit,name:'bash'},pass)).value,'native')
 assert.equal((await execute({...edit,arguments:{file_path:'new.ts'}},pass)).value,'native')
 const first=readSymbol()
 assert.equal(first.source,demo)
 const prefix='function inserted(){}\n'
 writeFileSync(join(repo,'revision.ts'),prefix+demo)
 const blocked=await execute(write,forbidden)
 assert.equal(blocked.error.info.code,'stale_file')
 assert.equal((await execute(edit,forbidden)).error.info.code,'stale_file')
 assert.equal(readFileSync(join(repo,'revision.ts'),'utf8'),prefix+demo)
 const moved=readSymbol({known_revision:first.revision})
 assert.equal(moved.unchanged,true)
 assert.notEqual(moved.symbol.id,first.symbol.id)
 assert.equal(moved.symbol.line,2)
 const refreshed=await prepare(restored.messages)
 const latestMap=refreshed.messages.at(-1).content[0].text
 assert.notEqual(latestMap,mapText)
 assert.match(latestMap,/revisionExample/)
 assert.ok(latestMap.includes(String(moved.symbol.id)))
 onEvent(request.agent.session,{...message})
 for(let i=0;i<50&&!(await status()).performance.experiment.runs[0]?.snapshots;i++)await delay(30)
 const withMap=(await status()).performance.experiment.runs[0]
 assert.equal(withMap.snapshots,true)
 assert.equal(withMap.guarded,true)
 assert.ok(withMap.context_hits>=1)
 assert.equal((await execute(write,pass)).value,'native')
 const beforeParallel=(await status()).performance.experiment.splits.guards[root]
 assert.deepEqual(beforeParallel,{matched:2,conflicts:2,expired:0})
 let dispatched=0
 const competing=async()=>{
  dispatched++
  await delay(50)
  writeFileSync(join(repo,'revision.ts'),prefix+demo+'\n// changed')
  return pass()
 }
 const results=await Promise.all([execute(edit,competing),execute(write,competing)])
 assert.equal(dispatched,1)
 assert.equal(results.filter(r=>r.error?.info?.code==='stale_file').length,1)
 writeFileSync(join(repo,'revision.ts'),prefix+demo)
 assert.ok(withMap.snapshot_visible>=withMap.snapshot_tokens&&withMap.snapshot_standard>0)
 assert.ok(withMap.snapshot_tokens>0&&withMap.snapshot_tokens<=withMap.snapshot_base)
 const guardedLocal=await autoStep('Fix revisionExample in revision.ts')
 assert.match(guardedLocal.messages.at(-1).content[0].text,/^Atlas snapshot /)
 await save(true,false,false,false)
 assert.equal((await execute(write,pass)).value,'native')
 const fallback=await prepare(refreshed.messages)
 assert.equal(fallback.messages.length,2)
 assert.match(fallback.messages[1].content[0].text,/^Atlas local matches /)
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
 const callers=Array.from({length:6},(_,i)=>'function entryPoint'+i+'(){historyTarget()}').join('\n')
 writeFileSync(join(repo,'flow.ts'),'function historyTarget(){}\n'+callers+'\nfunction sibling(){}\nfunction hiddenCaller(){sibling()}')
 const impact=format=>tool('get_impact',{root,q:'historyTarget',format,token_budget:3000})
 for(let i=0;i<60;i++){
  if(impact('balanced').links?.length>=6)break
  await delay(80)
 }
 const plain=impact('balanced')
 await save(true,false,true,true)
 for(let i=0;i<80&&(await status()).performance.pending;i++)await delay(100)
 assert.equal((await status()).performance.pending,0)
 await delay(350)
 const focus=await prepare([{...workspaceQuery[0],id:'flow',content:[{type:'text',text:'Where is historyTarget defined?'}]}])
 assert.doesNotMatch(focus.messages.at(-1).content[0].text,/caller flow.ts:\d+ hiddenCaller/)
 const flowEdit={...edit,arguments:{...edit.arguments,file_path:'flow.ts'}}
 await execute(flowEdit,async()=>({isError:true}))
 const failed=await prepare(focus.messages)
 assert.equal(failed.messages.at(-1).id,focus.messages.at(-1).id)
 await execute(flowEdit,pass)
 const prefetched=await prepare(failed.messages)
 assert.match(prefetched.messages.at(-1).content[0].text,/caller flow.ts:\d+ hiddenCaller/)
 const flowRepeat=await prepare(prefetched.messages)
 assert.equal(flowRepeat.messages.at(-1).id,prefetched.messages.at(-1).id)
 await save(true,false,false,false)
 const table=impact('table')
 assert.ok(plain.links.length>=6)
 assert.equal(table.links.rows.length,plain.links.length)
 const restoredEdges=table.links.rows.map(row=>{
  const edge={node:{}}
  table.links.columns.forEach((key,i)=>{
   if(key.startsWith('node.'))edge.node[key.slice(5)]=row[i]
   else edge[key]=row[i]
  })
  return edge
 })
 assert.deepEqual(restoredEdges,plain.links)
 const graphStats=(await status()).metrics.get_impact.experiment
 assert.ok(graphStats.before>graphStats.after)
 console.log('Impact sample',graphStats.before,graphStats.after)
 const codeListed=()=>JSON.parse(execFileSync(entry.command,entry.args,{input:JSON.stringify({id:9,jsonrpc:'2.0',method:'tools/list'})+'\n',encoding:'utf8'})).result.tools.some(t=>t.name==='atlas_code')
 assert.ok(codeListed())
 const pipeline={q:'historyTarget',steps:['callers','callees'],token_budget:3000}
 const packed=tool('atlas_code',pipeline)
 const ptcStats=(await status()).metrics.atlas_code.projects[root]
 assert.equal(ptcStats.queries,8)
 assert.equal(ptcStats.partial,0)
 const separate=[tool('search_code',{q:pipeline.q,format:'balanced',token_budget:3000}),tool('get_impact',{id:packed.seed,depth:1})]
 const expected=[]
 for(const link of separate[1].links){
  const flow=tool('trace_flow',{id:link.node.id,depth:1})
  separate.push(flow)
  for(const {node,type,via,depth} of flow.links)expected.push([node.id,node.name,node.file,node.line,type,via,depth])
 }
 assert.deepEqual([...packed.rows].sort(),expected.sort())
 assert.ok(expected.length>=6)
 const tokensOf=v=>tool('count_tokens',{text:JSON.stringify(v)}).tokens
 assert.equal(ptcStats.separate,separate.reduce((n,v)=>n+tokensOf(v),0))
 assert.equal(ptcStats.packed,tokensOf(packed))
 assert.ok(ptcStats.separate>ptcStats.packed)
 console.log('Code Mode sample',ptcStats.queries,ptcStats.separate,ptcStats.packed)
 assert.equal(tool('atlas_code',{id:packed.seed,steps:['callers'],token_budget:64}).truncated,true)
 const partial=(await status()).metrics.atlas_code.projects[root]
 assert.equal(partial.partial,1)
 assert.equal(partial.separate,ptcStats.separate)
 assert.equal(partial.packed,ptcStats.packed)
 assert.throws(()=>tool('atlas_code',{...pipeline,steps:['remember_decision']}),/Unknown graph operation/)
 assert.throws(()=>tool('atlas_code',{...pipeline,id:packed.seed}),/Specify either/)
 const autoContext=args=>tool('get_task_context',{token_budget:3000,...args})
 const autoRows=autoContext({q:'Кто вызывает historyTarget?'})
 assert.equal(autoRows.rows.length,6)
 const autoExplore=autoContext({id:packed.seed,q:'refactor historyTarget'})
 assert.equal(autoExplore.callers.length,6)
 assert.ok(autoExplore.source.includes('historyTarget'))
 assert.ok(autoContext({id:packed.seed}).source.includes('historyTarget'))
 assert.ok(autoContext({q:'who calls historyTarget',explore:false}).rows===undefined)
 autoContext({q:'who calls nonexistentSymbol'})
 const routes=(await status()).metrics.get_task_context.routing
 assert.equal(routes.code.projects[root].calls,1)
 assert.equal(routes.explore.projects[root].calls,1)
 assert.equal(routes.mcp.projects[root].fallback,1)
 assert.equal(routes.code.tokens,tokensOf(autoRows))
 await save(false)
 assert.equal(autoContext({q:'who calls historyTarget'}).rows,undefined)
 assert.equal(codeListed(),false)
 assert.throws(()=>tool('atlas_code',pipeline),/Enable Experimental/)
 await save(true,false,false,false)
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
  for(const prompt of ['Hello','Объясни что здесь происходит','Почини баг, но не запускай команду','Fix typo','Fix the title in sample.ts','Почини заголовок в sample.ts']){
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
 const note=JSON.parse(routePrompt('codex','Implement dashboard')).hookSpecificOutput.additionalContext
 assert.match(note,/^Atlas local matches/)
 assert.doesNotMatch(note,/team_task|atlas_resume|Atlas routed/)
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
