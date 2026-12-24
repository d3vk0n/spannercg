#!/usr/bin/env node
// Publish an Atlas GitHub release from locally built artifacts.
// Token comes from the git credential helper, nothing is stored here.
// GitHub deletes a release together with its tag: move the tag first, then upload
// every asset, otherwise the previous release and its files are already gone.
import {readFileSync} from 'node:fs'
import {basename} from 'node:path'
import {spawnSync} from 'node:child_process'
const repo=process.env.ATLAS_REPO||'d3vk0n/spannercg'
const flag=name=>{const i=process.argv.indexOf('--'+name);return i<0?null:process.argv[i+1]}
const index=process.argv.indexOf('--assets')
const assets=index<0?[]:process.argv.slice(index+1).filter(v=>!v.startsWith('--'))
const tag=flag('tag'),name=flag('name'),body=flag('body')
if(!tag||!name||!body||!assets.length){
 console.error('usage: publish-release.mjs --tag atlas-0.9.2 --name "Atlas 0.9.2" --body NOTES.md --assets file [file …] [--draft]')
 process.exit(2)
}
const token=spawnSync('git',['credential','fill'],{input:'protocol=https\nhost=github.com\n\n',encoding:'utf8'})
 .stdout.split('\n').find(l=>l.startsWith('password='))?.slice(9)
if(!token)throw Error('No github.com credential returned by the git helper')
const types={'application/gzip':['.gz','.tgz'],'application/zip':['.zip'],'text/plain':['SHA256SUMS','.md','.txt']}
const typeOf=f=>Object.entries(types).find(([t,e])=>e.some(x=>f.endsWith(x)))?.[0]??'application/octet-stream'
const api=async(path,method='GET',json)=>{
 const r=await fetch('https://api.github.com'+path,{method,headers:{Authorization:'Bearer '+token,Accept:'application/vnd.github+json',
  'X-GitHub-Api-Version':'2022-11-28',...(json?{'Content-Type':'application/json'}:{})},body:json?JSON.stringify(json):undefined})
 const text=await r.text()
 if(!r.ok)throw Error(`${method} ${path}: ${r.status} ${text.slice(0,300)}`)
 return text?JSON.parse(text):{}
}
const ref=await api(`/repos/${repo}/git/ref/tags/${tag}`).catch(()=>null)
if(!ref)throw Error(`Tag ${tag} is not on ${repo}. Push it first.`)
console.log('tag',tag,'→',ref.object.sha.slice(0,7))
const found=await api(`/repos/${repo}/releases/tags/${tag}`).catch(()=>null)
const data={name,tag_name:tag,body:readFileSync(body,'utf8'),draft:process.argv.includes('--draft'),prerelease:process.argv.includes('--prerelease')}
const release=found?await api(`/repos/${repo}/releases/${found.id}`,'PATCH',data):await api(`/repos/${repo}/releases`,'POST',data)
console.log(found?'updated release':'created release',release.html_url)
for(const file of assets){
 const asset=basename(file)
 const old=(await api(`/repos/${repo}/releases/${release.id}/assets`)).find(a=>a.name===asset)
 if(old)await api(`/repos/${repo}/releases/assets/${old.id}`,'DELETE')
 const r=await fetch(`https://uploads.github.com/repos/${repo}/releases/${release.id}/assets?name=${encodeURIComponent(asset)}`,
  {method:'POST',headers:{Authorization:'Bearer '+token,Accept:'application/vnd.github+json','Content-Type':typeOf(asset)},body:readFileSync(file)})
 const text=await r.text()
 if(!r.ok)throw Error(`upload ${asset}: ${r.status} ${text.slice(0,200)}`)
 console.log('  ▲',asset,JSON.parse(text).size,'bytes')
}
const list=(await api(`/repos/${repo}/releases/${release.id}/assets`)).map(a=>a.name)
console.log('assets:',list.join(', '))
const sums=assets.find(f=>basename(f)==='SHA256SUMS')
if(sums){
 const want=readFileSync(sums,'utf8').split('\n').map(l=>l.trim().split(/\s+/)[1]).filter(Boolean)
 const missing=want.filter(n=>!list.includes(n))
 if(missing.length)throw Error(`Release lacks assets listed in SHA256SUMS: ${missing.join(', ')}`)
 console.log('SHA256SUMS covers',want.length,'files and all of them are attached')
}
console.log(release.html_url)
