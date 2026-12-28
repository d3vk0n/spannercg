// Replay tool results once per session, without sending messages to a model.
import {spawn} from 'node:child_process'
import {createInterface} from 'node:readline'
import {once} from 'node:events'
import {pipeline} from 'node:stream/promises'
import {fileURLToPath} from 'node:url'
import {compactReads,compactHistory} from '../plugin/context.mjs'

const [tokenizer,...files]=process.argv.slice(2)
if(!files.length)throw Error('Usage: node scripts/context-replay.mjs tokenizer.json session.v4.jsonl.zstd ...')
const root=fileURLToPath(new URL('../',import.meta.url))
const meter=spawn('cargo',['run','--quiet','--offline','--example','context_meter','--manifest-path',root+'Cargo.toml','--',tokenizer],{stdio:['pipe','pipe','inherit']})
const closed=once(meter,'close')
let totals=''
meter.stdout.setEncoding('utf8').on('data',s=>totals+=s)
const stats={sessions:files.length,results:0,duplicates:0,ranges:0,reusedLines:0,reusedSymbols:0,bytes:0}
async function* pairs(){
 for(const file of files){
  const messages=[],calls=new Map()
  const decoder=spawn('zstd',['-dc','--',file],{stdio:['ignore','pipe','inherit']})
  const done=once(decoder,'close')
  for await(const line of createInterface({input:decoder.stdout,crlfDelay:Infinity})){
   if(!line)continue
   let event
   try{event=JSON.parse(line)}catch{throw Error('Invalid event in session log')}
   if(event.type==='tool/call'){
    const {callId,name}=event.data
    calls.set(callId,['bash','read','grep'].includes(name)?name:name?.startsWith('mcp__atlas__')?'atlas':'other')
   }
   if(['assistant/message','tool/result'].includes(event.type)&&event.data?.message)messages.push(event.data.message)
  }
  if((await done)[0]!==0)throw Error('Failed to decompress session')
  const compact=compactReads(messages)
  const history=compactHistory(compact.messages)
  for(const key of ['historyBefore','historyAfter','historyResults','historySuites','historyRanges'])stats[key]=(stats[key]??0)+history[key]
  for(const key of ['duplicates','ranges','reusedLines','reusedSymbols','bytes'])stats[key]+=compact[key]
  for(const [i,msg] of messages.entries()){
   if(msg.role!=='tool')continue
   stats.results++
   for(const [j,block] of msg.content.entries()){
    if(block.type==='text')yield JSON.stringify([calls.get(msg.toolCallId)??"other",block.text,history.messages[i].content[j].text])+'\n'
   }
  }
 }
}
await pipeline(pairs(),meter.stdin)
const [code]=await closed
if(code!==0)throw Error('Token meter failed')
console.log(JSON.stringify({...stats,...JSON.parse(totals)},null,2))
