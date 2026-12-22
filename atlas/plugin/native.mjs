import {fileURLToPath} from 'node:url'
import {createHash} from 'node:crypto'
import {readFileSync,chmodSync} from 'node:fs'
export function executable(){
 const file=process.platform+'-'+process.arch+(process.platform==='win32'?'.exe':'')
 const checks=JSON.parse(readFileSync(new URL('checksums.json',import.meta.url)))
 if(!checks[file])throw Error('Atlas package is missing '+file+'. Install the matching platform package.')
 const binary=fileURLToPath(new URL('bin/'+file,import.meta.url))
 if(createHash('sha256').update(readFileSync(binary)).digest('hex')!==checks[file])throw Error('Atlas binary integrity check failed')
 if(process.platform!=='win32')chmodSync(binary,0o755)
 return binary
}
