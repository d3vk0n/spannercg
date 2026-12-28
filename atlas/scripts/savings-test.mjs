import assert from 'node:assert/strict'
import {readFileSync} from 'node:fs'
import {runInNewContext} from 'node:vm'
const html=readFileSync(new URL('../index.html',import.meta.url),'utf8')
const script=html.split('<script>')[1].split('</script>')[0]
new Function(script)
const totals=runInNewContext(script.slice(script.indexOf('function savingTotals'),script.indexOf('function renderSavings'))+';savingTotals')
const a={calls:3,measured_calls:2,baseline_tokens:100,result_tokens:45,reuse_tokens:40,trimmed:80}
const b={calls:1,measured_calls:1,baseline_tokens:10,result_tokens:13}
const metrics={read:{...a,projects:{a,b}},search:{calls:1,measured_calls:1,baseline_tokens:50,result_tokens:30,table_tokens:15}}
const all=totals(metrics)
assert.equal(all.saved,75)
assert.equal(all.legacy,1)
assert.equal(all.ratio,.5)
assert.equal(all.other,20)
assert.equal(all.reuse+all.tables+all.other,all.saved)
assert.equal(totals(metrics,'a').saved,55)
assert.equal(totals(metrics,'b').saved,-3)
assert.equal(totals({old:{calls:100,trimmed:200}}).ratio,null)
assert.equal(totals({extra:{measured_calls:1,calls:1,result_tokens:5}}).saved,-5)

const cost=runInNewContext(script.slice(script.indexOf('function runCost'),script.indexOf('function renderRuns'))+';runCost')
const run={input:100,read:900,write:0,output:50}
assert.equal(cost(run,{input:'1',read:'0.1',output:'2'}),290/1e6)
assert.equal(cost(run,{input:'1',read:'',output:'2'}),null)
assert.equal(cost(run,{input:'1',read:'0',output:'0'}),100/1e6)
assert.equal(cost({...run,write:100},{input:'1',read:'1',output:'2'}),null)
assert.equal(cost(run,{input:-1,read:1,output:1}),null)

const {compactReads}=await import('../plugin/context.mjs')
const pair=(id,text,name='grep',args='{}')=>[
 {role:'assistant',content:[{type:'tool-call',name,id,arguments:args}]},
 {role:'tool',source:{kind:'tool',callId:id},toolCallId:id,content:[{type:'text',text}]}
]
const large='поиск\n'.repeat(160)
const first=pair('a',large)
const next=pair('b',large)
const compact=compactReads([...first,...next])
assert.equal(compact.duplicates,1)
assert.ok(compact.bytes>0)
assert.equal(next[1].content[0].text,large)
for(const other of [pair('c',large+'!'),pair('d',large,'read'),pair('e',large,'grep','{"offset":2}'),pair('f',large,'bash')]){
 assert.equal(compactReads([...first,...other]).duplicates,0)
}
assert.equal(compactReads(next).duplicates,0)
assert.equal(compactReads([...first,next[0],{...next[1],isError:true}]).duplicates,0)
assert.equal(compactReads([...first,next[0],{...next[1],content:[...next[1].content,{type:'image'}]}]).duplicates,0)

// Exercise the dashboard selection and comparison logic with a minimal DOM.
function select(){
 return {options:[],value:'',get length(){return this.options.length},
  replaceChildren(...options){this.options=options;this.value=options[0]?.value??''}}
}
const nodes={savingRoot:{value:'/a'},runs:{},runCurrent:select(),runBase:select(),
 runStats:{rows:[],replaceChildren(){this.rows=[]},append(row){this.rows.push(row)}}}
const ui={en:true,$:id=>nodes[id],document:{querySelectorAll:()=>[]},
 Option:class{constructor(label,value){this.label=label;this.value=value}},
 el:(tag,text)=>({tag,text,cells:[],append(...cells){this.cells.push(...cells)}})}
const draw=runInNewContext(script.slice(script.indexOf('function runCost'),script.indexOf('\nfor(const input of document.querySelectorAll(\'#runRates'))+';renderRuns',ui)
const session={...run,root:'/a',model:'deepseek',tag:'abcd',reuse:false,calls:3,reads:2,greps:1,bash:4,duplicates:0,bytes:0,
 elapsed_ms:12500,compactions:1,context_hits:2,atlas_calls:5,other_calls:3,tests:2,test_failures:1}
const baseline={...session,reuse:true,calls:2,elapsed_ms:10000,compactions:0,context_hits:1,atlas_calls:4,other_calls:2,tests:1,test_failures:0}
const runs=[session,baseline,{...session,root:'/b'},{...session,model:'deepseek-pro'}]
const state={performance:{experiment:{runs}}}
draw(state)
assert.equal(nodes.runCurrent.length,3)
assert.equal(nodes.runBase.length,2)
nodes.runBase.value=nodes.runBase.options[1].value
draw(state)
assert.deepEqual(nodes.runStats.rows[1].cells.map(c=>c.text),['Steps (model replies)','3','2','1'])
for(const [label,values] of [
 ['Observed time, s',['12.5','10','2.5']],['Compactions',['1','0','1']],
 ['Atlas context hits',['2','1','1']],['Atlas tool calls',['5','4','1']],
 ['Other tool calls',['3','2','1']],['Test command runs',['2','1','1']],
 ['Failed test command runs',['1','0','1']]]){
 const row=nodes.runStats.rows.find(r=>r.cells[0].text===label)
 assert.deepEqual(row.cells.slice(1).map(c=>c.text),values,label)
}
nodes.savingRoot.value='/empty'
draw(state)
assert.equal(nodes.runs.hidden,true)

const fileRead=(id,start,end,edit=0,path='/a/main.rs')=>{
 const lines=Array.from({length:end-start+1},(_,i)=>start+i+': '+(start+i===edit?'CHANGED':('word '.repeat(16))))
 const text=['<path>'+path+'</path>','<type>file</type>','<content>',...lines,'','(End of file - total '+end+' lines)','</content>'].join('\n')
 return pair(id,text,'read',JSON.stringify({file_path:path,offset:start}))
}
const old=fileRead('r1',1,20)
const update=fileRead('r2',10,25,15)
const latest=fileRead('r3',10,25,15)
const diff=compactReads([...old,...update,...latest])
// The isolated short changed line remains verbatim even in the third request.
assert.equal(diff.reusedLines,25)
assert.equal(diff.ranges,5)
assert.match(diff.messages[5].content[0].text,/15: CHANGED/)
assert.match(diff.messages[3].content[0].text,/15: CHANGED/)
assert.match(diff.messages[3].content[0].text,/21: word/)
assert.match(diff.messages[5].content[0].text,/10-14 identical to visible read r1/)
assert.match(diff.messages[5].content[0].text,/21-25 identical to visible read r2/)
assert.equal(compactReads(update).messages,update)
assert.equal(compactReads([...old,...fileRead('x',10,25,0,'/b/main.rs')]).duplicates,0)
const args={root:'/a',session_id:'s'}
const reply={symbol:{id:42,file:'src.rs',line:9,end:33},source:large,revision:'a'.repeat(20)}
const symbol=(id,fields={},params={})=>pair(id,JSON.stringify({...reply,...fields}),'mcp__atlas__get_symbol',JSON.stringify({...args,...params}))
const src=symbol('m1')
const context=pair('m2',JSON.stringify({...reply,tests:[1,2]}),'mcp__atlas__get_task_context',JSON.stringify(args))
const both=compactReads([...src,...context])
assert.equal(both.reusedSymbols,1)
assert.deepEqual(JSON.parse(both.messages[3].content[0].text),{symbol:reply.symbol,revision:reply.revision,tests:[1,2],source_ref:{tool_call:'m1',revision:reply.revision}})
for(const fields of [{revision:'b'.repeat(20)},{source:large+'!'},{truncated:true},{symbol:{...reply.symbol,line:10}}]){
 assert.equal(compactReads([...src,...symbol('m3',fields)]).duplicates,0)
}
for(const params of [{root:'/b'},{session_id:'t'},{force_source:true},{reset_session:true},{format:'full'}]){
 assert.equal(compactReads([...src,...symbol('m4',{},params)]).duplicates,0)
}

// A workspace run must not merge with a native run of the same model/session.
const mapped={...session,snapshots:true,snapshot_base:450,snapshot_tokens:150,snapshot_visible:450,snapshot_standard:210}
nodes.savingRoot.value='/a'
draw({performance:{experiment:{runs:[mapped,session]}}})
assert.equal(nodes.runCurrent.length,2)
assert.equal(nodes.runBase.length,2)
nodes.runCurrent.value=nodes.runCurrent.options[0].value
draw({performance:{experiment:{runs:[mapped,session]}}})
for(const [prefix,value] of [['Visible map text','450'],['Ordinary hints','210'],['New map text','150']]){
 const row=nodes.runStats.rows.find(r=>r.cells[0].text.startsWith(prefix))
 assert.equal(row.cells[1].text,value)
}

const guardTotals=runInNewContext(script.slice(script.indexOf('function guardTotals'),script.indexOf('function renderSavings'))+';guardTotals')
const guardedProjects={'/a':{matched:3,conflicts:1,expired:2},'/b':{matched:4,conflicts:3,expired:0}}
assert.deepEqual({...guardTotals(guardedProjects)},{matched:7,conflicts:4,expired:2})
assert.deepEqual({...guardTotals(guardedProjects,'/a')},guardedProjects['/a'])
assert.deepEqual({...guardTotals(undefined,'/new')},{matched:0,conflicts:0,expired:0})
draw({performance:{experiment:{runs:[mapped,{...mapped,guarded:true}]}}})
assert.equal(nodes.runCurrent.length,2)
assert.ok(nodes.runCurrent.options[1].label.includes('guard'))

const {compactHistory}=await import('../plugin/context.mjs')
const shell=(id,text,command='sed -n 1,80p sample.rs')=>pair(id,text,'bash',JSON.stringify({command}))
const replyEnd={role:'assistant',content:[]}
const big=Array.from({length:36},(_,i)=>'line '+i+' '+('ячейка '.repeat(5))).join('\n')
const original=shell('original',big)
const copy=shell('second',big+'\nnew line','cd ./repo && cat sample.rs')
const fresh=[...original,...copy]
assert.equal(compactHistory(fresh).messages,fresh)
const input=[...fresh,replyEnd]
const folded=compactHistory(input)
assert.equal(folded.historyRanges,1)
assert.equal(folded.historyResults,1)
assert.match(folded.messages[3].content[0].text,/bash original, output lines 1-36\]\nnew line/)
assert.equal(folded.historyBefore-folded.historyAfter,Buffer.byteLength(copy[1].content[0].text)-Buffer.byteLength(folded.messages[3].content[0].text))
assert.equal(input[3].content[0].text,big+'\nnew line')
assert.equal(compactHistory([...copy,replyEnd]).messages[1].content[0].text,big+'\nnew line')
const modified=big.replace('line 18','new value 18')
const changed=compactHistory([...original,...shell('later',modified),replyEnd])
assert.match(changed.messages[3].content[0].text,/new value 18/)
assert.equal(changed.historyRanges,2)
const cargo='running 2 tests\ncustom output\n..\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s\n'
const verified=compactHistory([...shell('pass',cargo,'cargo test -q'),replyEnd])
assert.equal(verified.historySuites,1)
assert.match(verified.messages[1].content[0].text,/custom output\n\[Cargo 1: 2 passed, 0 failed, 0.02s\]/)
for(const text of ['warning: check\n'+cargo,'error[E0308]: diagnostic\n'+cargo,cargo.replace('0 failed','1 failed'),cargo+'running 4 tests',cargo.replace('2 passed','1 passed'),cargo+'\nexit code: 1']){
 assert.equal(compactHistory([...shell('test',text,'cargo test'),replyEnd]).historyResults,0)
}
assert.equal(compactHistory([...original,copy[0],{...copy[1],isError:true},replyEnd]).historyResults,0)
assert.equal(compactHistory([...original,...shell('z',big,'python script.py'),replyEnd]).historyResults,0)
assert.equal(compactHistory([...input,...shell('long','x'.repeat(150000)),replyEnd]).messages[3].content[0].text,folded.messages[3].content[0].text)
const withHistory={...session,history:true,history_before:1000,history_after:700,history_ranges:2,history_results:3,history_suites:1}
nodes.runCurrent.value=''
draw({performance:{experiment:{runs:[withHistory,session]}}})
assert.equal(nodes.runCurrent.length,2)
assert.equal(nodes.runStats.rows.find(r=>r.cells[0].text==='Bash history reduction').cells[1].text,'30%')

nodes.experimentStats={items:[],replaceChildren(...args){this.items=args},append(...args){this.items.push(...args)}}
const drawExperiment=runInNewContext(script.slice(script.indexOf('function renderExperiment'),script.indexOf('const teamWords'))+';renderExperiment',ui)
drawExperiment({settings:{},metrics:{get_impact:{experiment:{before:507,after:380,calls:1,changed:1,us:40}}}})
assert.deepEqual(nodes.experimentStats.items.find(e=>e.tag==='table').cells[1].cells.map(c=>c.text),['get_impact','1 / 1',507,380,127])

const codeTotals=runInNewContext(script.slice(script.indexOf('function codeModeTotals'),script.indexOf('function renderSavings'))+';codeModeTotals')
const plans={atlas_code:{plans:3,partial:1,queries:10,separate:200,packed:120,projects:{a:{plans:1,partial:0,queries:1,separate:30,packed:40}}}}
assert.equal(codeTotals(plans).saved,80)
assert.equal(codeTotals(plans,'a').saved,-10)
assert.equal(codeTotals(plans,'b'),null)
const routeRows=runInNewContext(script.slice(script.indexOf('function routeRows'),script.indexOf('function renderSavings'))+';routeRows')
const row={calls:2,tokens:300,us:8000,partial:1,errors:0,fallback:0}
const traffic={get_task_context:{routing:{code:{...row,projects:{a:row}},mcp:{...row,fallback:1}}}}
assert.deepEqual([...routeRows(traffic,'a')[0]],['Code Mode',2,300,150,4,1,0,0])
assert.equal(routeRows(traffic)[0][7],1)
assert.equal(routeRows({},'a').length,0)
const panelNode=(tag,text)=>({tag,text,style:{},cells:[],setAttribute(){},append(...items){this.cells.push(...items)},replaceChildren(...items){this.cells=items}})
const panel={globalSaving:panelNode(),projectSaving:panelNode(),projectCard:{},savingRoot:{length:1,value:'a',options:[{value:'a'}]}}
const paintSavings=runInNewContext(script.slice(script.indexOf('function savingTotals'),script.indexOf("$('savingRoot').onchange"))+';renderSavings',{...ui,el:panelNode,$:id=>panel[id],tr:x=>x,renderRuns(){}})
paintSavings({metrics:traffic,roots:['a'],settings:{}})
const renderedRoutes=box=>box.cells.find(x=>x.style.overflowX==='auto').cells[0].cells
assert.equal(renderedRoutes(panel.globalSaving).length,3)
assert.equal(renderedRoutes(panel.projectSaving)[1].cells[0].text,'Code Mode')
