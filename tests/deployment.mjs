import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {mkdirSync, readFileSync, writeFileSync} from 'node:fs'
import {createHash} from 'node:crypto'

const docker = (args, input) => execFileSync('docker', args, {
  encoding: 'utf8', input, stdio: ['pipe', 'pipe', 'inherit']
}).trim()

const config = JSON.parse(docker(['compose', 'config', '--format', 'json']))
const service = config.services.motorwatch
assert.notEqual(service.network_mode, 'host')
assert.equal(service.privileged ?? false, false)
assert.deepEqual(service.cap_drop, ['ALL'])
assert.equal(service.cap_add?.length ?? 0, 0)
assert.ok(service.security_opt?.includes('no-new-privileges:true'))
assert.equal(service.ports.length, 1)
const [port] = service.ports
assert.equal(port.host_ip, '127.0.0.1')
assert.equal(String(port.published), '5000')
assert.equal(port.target, 5000)
assert.equal(port.protocol, 'tcp')
console.log('Loopback publication passed')

const image = docker(['build', '--quiet', '.'])
assert.match(image, /^sha256:[a-f0-9]{64}$/)
const script = readFileSync('tests/runtime.sh', 'utf8').replaceAll('\r\n', '\n')
const isolated = ['run', '--rm', '--init', '--network', 'none', '--shm-size', '256m',
  '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges:true',
  '--tmpfs', '/tmp:size=256m,mode=1777']
for (const mode of ['standard', 'restricted']) {
  const args = [...isolated]
  if (mode === 'restricted') {
    args.push('--read-only')
    for (const dir of ['/data', '/keys', '/home/motors']) {
      args.push('--tmpfs', dir + ':uid=1000,gid=1000,mode=0700')
    }
  }
  console.log(mode, docker([...args, image, '--smoke']))
  console.log(docker([...args, '-i', '--entrypoint', 'bash', image, '-es', '--', mode], script))
}

const packages = docker([...isolated, '--entrypoint', 'dpkg-query', image, '-W'])
const lock = readFileSync('Cargo.lock')
const report = {
  revision: execFileSync('git', ['rev-parse', 'HEAD'], {encoding:'utf8'}).trim(),
  imageId: image,
  lockSha256: createHash('sha256').update(lock).digest('hex')
}
mkdirSync('target/review', {recursive: true})
writeFileSync('target/review/image.json', JSON.stringify(report, null, 2) + '\n')
writeFileSync('target/review/debian.tsv', packages + '\n')
writeFileSync('target/review/Cargo.lock', lock)
console.log('Build inventory saved in target/review')
