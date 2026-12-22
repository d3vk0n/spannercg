import {fileURLToPath} from 'node:url'
import {createHash} from 'node:crypto'
import {createReadStream} from 'node:fs'
import {readFile,chmod} from 'node:fs/promises'

// The executable must be verified before running any of its code.
export async function executable(){
 const file=process.platform+'-'+process.arch+(process.platform==='win32'?'.exe':'')
 const checks=JSON.parse(await readFile(new URL('checksums.json',import.meta.url),'utf8'))
 if(!checks[file])throw Error('Atlas package is missing '+file+'. Install the matching platform package.')
 const binary=fileURLToPath(new URL('bin/'+file,import.meta.url))
 const hash=createHash('sha256')
 for await(const part of createReadStream(binary,{highWaterMark:256*1024}))hash.update(part)
 if(hash.digest('hex')!==checks[file])throw Error('Atlas binary integrity check failed')
 if(process.platform!=='win32')await chmod(binary,0o755)
 return binary
}
