import assert from 'node:assert/strict'
import {execFileSync} from 'node:child_process'
import {appendFileSync, mkdirSync, readFileSync, writeFileSync} from 'node:fs'
import {createHash} from 'node:crypto'

const docker = (args, input) => execFileSync('docker', args, {
  encoding: 'utf8', input, stdio: ['pipe', 'pipe', 'inherit']
}).trim()

for (const file of ['docker-compose.yml', 'docker-compose.local.yml']) {
  const config = JSON.parse(docker(['compose', '-f', file, 'config', '--format', 'json']))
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
  assert.equal(service.container_name, 'motorwatch')
  assert.deepEqual(service.volumes.map(volume => volume.target), ['/data', '/keys'])
  if (file === 'docker-compose.yml') {
    assert.equal(service.image, 'imgarnservo/motorwatch:latest')
    assert.equal(service.build, undefined)
  } else {
    assert.ok(service.build.context)
    assert.notEqual(service.image, 'imgarnservo/motorwatch:latest')
  }
}
console.log('Loopback publication passed')

const revision = execFileSync('git', ['rev-parse', 'HEAD'], {encoding:'utf8'}).trim()
if (process.env.GITHUB_SHA) assert.equal(revision, process.env.GITHUB_SHA)
const image = docker(['build', '--quiet', '--label', `org.opencontainers.image.revision=${revision}`, '.'])
assert.match(image, /^sha256:[a-f0-9]{64}$/)
// The image has no shell, so the checks below run in a copy that adds one. The
// copy must start with every layer of the image that will be published.
docker(['compose', '-f', 'tests/compose.yml', 'build', '--quiet', 'runtime', 'shipped-tools'])
const layers = name => JSON.parse(docker(['image', 'inspect', '--format', '{{json .RootFS.Layers}}', name]))
const tools = 'motorwatch-tests-shipped-tools', shipped = layers(image)
assert.deepEqual(layers(tools).slice(0, shipped.length), shipped)
const script = readFileSync('tests/runtime.sh', 'utf8').replaceAll('\r\n', '\n')
const isolated = ['run', '--rm', '--network', 'none',
  '--cap-drop', 'ALL', '--security-opt', 'no-new-privileges:true']
for (const mode of ['standard', 'restricted']) {
  const args = [...isolated]
  if (mode === 'restricted') {
    args.push('--read-only', '--tmpfs', '/tmp')
    for (const dir of ['/data', '/keys', '/home/motors']) {
      args.push('--tmpfs', dir + ':uid=1000,gid=1000,mode=0700')
    }
  }
  console.log(mode, docker([...args, image, '--smoke']))
  console.log(docker([...args, '-i', '--entrypoint', 'bash', tools, '-es', '--', mode], script))
}

// The image takes its Debian files from this stage.
const packages = docker([...isolated, '--entrypoint', 'dpkg-query', 'motorwatch-tests-runtime', '-W'])
const lock = readFileSync('Cargo.lock')
const report = {
  revision,
  imageId: image,
  lockSha256: createHash('sha256').update(lock).digest('hex')
}
mkdirSync('target/review', {recursive: true})
writeFileSync('target/review/image.json', JSON.stringify(report, null, 2) + '\n')
writeFileSync('target/review/debian.tsv', packages + '\n')
writeFileSync('target/review/Cargo.lock', lock)
console.log('Build inventory saved in target/review')
if (process.env.GITHUB_OUTPUT) appendFileSync(process.env.GITHUB_OUTPUT, `image=${image}\n`)
