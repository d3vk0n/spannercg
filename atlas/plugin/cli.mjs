#!/usr/bin/env node
import {spawnSync} from 'node:child_process'
import {executable} from './native.mjs'
const r=spawnSync(await executable(),process.argv.length>2?process.argv.slice(2):['--help'],{stdio:'inherit'})
if(r.error)throw r.error
process.exitCode=r.status??1
