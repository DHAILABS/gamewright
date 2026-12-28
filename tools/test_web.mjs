// Exercise a copy of the exported game over file:// with the network disabled.
// Node 20+, Chrome or Chromium. No npm packages or HTTP server required.
import assert from 'node:assert/strict'
import {spawn} from 'node:child_process'
import {copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync} from 'node:fs'
import {tmpdir} from 'node:os'
import {join, resolve} from 'node:path'
import {setTimeout as sleep} from 'node:timers/promises'
import {pathToFileURL} from 'node:url'

const [file, nativeTrace, pictures] = process.argv.slice(2)
if (!file) throw Error('Usage: node tools/test_web.mjs vault.html [native.jsonl [screenshot-directory]]')
const env = {...process.env}
if (!env.GW_WEB_GPU) {
    // An inherited Vulkan driver can silently override headless SwiftShader.
    delete env.VK_DRIVER_FILES
    delete env.VK_ICD_FILENAMES
}
const directory = mkdtempSync(join(tmpdir(), 'gw web '))
const local = join(directory, 'Offline game.html')
copyFileSync(file, local)
const chrome = spawn(process.env.CHROME || 'google-chrome', [
    '--headless', '--disable-sync', '--no-first-run', '--disable-background-networking',
    '--user-data-dir=' + join(directory, 'profile'), '--remote-debugging-pipe',
    ...(process.env.GW_WEB_GPU ? ['--use-angle=gl'] : ['--use-angle=swiftshader', '--enable-unsafe-swiftshader']),
    'about:blank'
], {env, stdio: ['ignore', 'ignore', 'inherit', 'pipe', 'pipe']})

const pending = new Map(), errors = [], requests = []
let seq = 0, buffer = ''
chrome.stdio[4].setEncoding('utf8')
chrome.stdio[4].on('data', data => {
    buffer += data
    while (buffer.includes('\0')) {
        const i = buffer.indexOf('\0')
        const msg = JSON.parse(buffer.slice(0, i))
        buffer = buffer.slice(i + 1)
        pending.get(msg.id)?.(msg)
        pending.delete(msg.id)
        if (msg.method === 'Runtime.exceptionThrown') errors.push(msg.params.exceptionDetails.text)
        if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type === 'error') {
            errors.push(msg.params.args[0].description)
        }
        if (msg.method === 'Network.requestWillBeSent') requests.push(msg.params.request.url)
    }
})
const call = (method, params = {}, sessionId) => new Promise((done, fail) => {
    const id = ++seq
    pending.set(id, m => m.error ? fail(Error(JSON.stringify(m.error))) : done(m.result))
    chrome.stdio[3].write(JSON.stringify({method, params, sessionId, id}) + '\0')
})
const stopped = new Promise(resolve => chrome.once('close', resolve))
chrome.on('error', error => console.error(error.message))
const timeout = setTimeout(() => chrome.kill(), 150000)
try {
    const {targetId} = await call('Target.createTarget', {url: 'about:blank'})
    const {sessionId} = await call('Target.attachToTarget', {targetId, flatten: true})
    const ask = (method, params) => call(method, params, sessionId)
    const evaluate = async expression => {
        const result = await ask('Runtime.evaluate', {expression, returnByValue: true, awaitPromise: true, userGesture: true})
        if (result.exceptionDetails) throw Error(result.exceptionDetails.exception?.description || 'Evaluation failed')
        return result.result.value
    }
    const wait = async (condition, ms = 10000) => {
        const end = Date.now() + ms
        do {
            assert.deepEqual(errors, [])
            if (await evaluate(condition)) return
            await sleep(80)
        } while (Date.now() < end)
        throw Error('Timed out waiting for ' + condition + '\n' + await evaluate('document.body.innerText'))
    }
    const size = (width, height) => ask('Emulation.setDeviceMetricsOverride', {width, height, deviceScaleFactor: 1, mobile: false})
    const key = (code, down) => ask('Input.dispatchKeyEvent', {type: down ? 'keyDown' : 'keyUp', code})
    const tap = async code => { await key(code, true); await key(code, false) }
    const click = id => evaluate('document.getElementById(' + JSON.stringify(id) + ').click()')
    const shot = async name => {
        if (!pictures) return
        const {data} = await ask('Page.captureScreenshot', {format: 'jpeg', quality: 94})
        writeFileSync(join(pictures, name + '.jpg'), Buffer.from(data, 'base64'))
    }
    await ask('Runtime.enable')
    await ask('Page.enable')
    await ask('Network.enable')
    await ask('Network.emulateNetworkConditions', {offline: true, latency: 0, downloadThroughput: 0, uploadThroughput: 0})
    // Observe the actual frame packet without adding a debug API to the game.
    await ask('Page.addScriptToEvaluateOnNewDocument', {source: `
        const instantiate = WebAssembly.instantiate.bind(WebAssembly)
        WebAssembly.instantiate = async (...args) => {
            const result = await instantiate(...args)
            const e = result.instance.exports
            window.frame = () => JSON.parse(new TextDecoder().decode(
                new Uint8Array(e.memory.buffer,e.gw_ptr(),e.gw_len())))[0]
            window.gameModule = result.module
            return result
        }
        window.el = id => document.getElementById(id)
    `})
    await size(1280, 800)
    const url = pathToFileURL(resolve(local)).href
    await ask('Page.navigate', {url})
    await wait('document.title==="The Tide Vault" && el("task").textContent.length > 0')
    assert.equal(await evaluate('navigator.onLine'), false)
    assert.equal(await evaluate('WebAssembly.Module.imports(gameModule).length'), 0)
    console.log('Graphics', await evaluate(`(() => {
        const gl=el('scene').getContext('webgl2')
        const info=gl.getExtension('WEBGL_debug_renderer_info')
        return info && gl.getParameter(info.UNMASKED_RENDERER_WEBGL)
    })()`))
    await shot('desktop')
    if (nativeTrace) {
        const trace = readFileSync(nativeTrace, 'utf8').trim().split('\n').slice(1).map(row => JSON.parse(row).detail)
        assert.equal(trace.length, 18)
        const actual = await evaluate(`(() => {
            const e = new WebAssembly.Instance(gameModule,{}).exports
            if (!e.gw_init()) throw Error('Init failed')
            return Array.from({length:18}, (_,i)=>{
                if (!e.gw_step(i,1,1.6,0,0,0,0,8)) throw Error('Step failed')
                return JSON.parse(new TextDecoder().decode(new Uint8Array(e.memory.buffer,e.gw_ptr(),e.gw_len())))[0].detail
            })
        })()`)
        assert.deepEqual(actual, trace)
        console.log('Matched all 18 native checkpoints')
    }
    await size(640, 400)
    await click('sound')
    await wait('el("sound").ariaPressed==="true"')
    const mouse = (type, x) => ask('Input.dispatchMouseEvent', {type, x, y: 210, button: 'left'})
    await mouse('mousePressed', 320)
    await mouse('mouseMoved', 410)
    await mouse('mouseReleased', 410)
    await wait('frame().forward[0]>.2')
    await tap('KeyR')
    await wait('Math.abs(frame().forward[0])<.001')
    await key('KeyW', true)
    await wait('frame().detail.collected===1', 20000)
    await tap('Escape')
    await key('KeyW', false)
    assert.equal(await evaluate('el("message").textContent'), 'Paused')
    const before = await evaluate('frame().detail')
    await click('resume')
    await sleep(350)
    assert.deepEqual(await evaluate('frame().detail'), before)
    await tap('KeyR')
    await wait('frame().detail.collected===0')
    await size(390, 844)
    await wait('el("scene").width===390')
    assert.equal(await evaluate('document.documentElement.scrollWidth'), 390)
    await shot('portrait')
    await ask('Emulation.setTouchEmulationEnabled', {enabled: true, maxTouchPoints: 2})
    const touch = (type, touchPoints) => ask('Input.dispatchTouchEvent', {type, touchPoints})
    await touch('touchStart', [{id:1,x:66,y:680},{id:2,x:305,y:410}])
    await touch('touchMove', [{id:1,x:66,y:610},{id:2,x:355,y:390}])
    await wait('frame().forward[0]>.2 && frame().detail.position[1]<11.6')
    await touch('touchCancel', [])
    await wait('getComputedStyle(el("stick")).display==="none"')
    const position = await evaluate('frame().detail.position')
    await sleep(300)
    assert.deepEqual(await evaluate('frame().detail.position'), position)
    console.log('Mouse, keyboard, pause, restart, audio toggle and two simultaneous touches passed')
    await size(512, 320)
    await evaluate('window.lose=el("scene").getContext("webgl2").getExtension("WEBGL_lose_context"); lose.loseContext()')
    await wait('el("message").textContent.includes("Restoring")')
    await evaluate('lose.restoreContext()')
    await wait('el("message").textContent==="Paused"')
    await click('resume')
    await wait('el("scene").width===512')
    assert.deepEqual(await evaluate('frame().detail.position'), position)
    await click('watch')
    await wait('frame().detail.collected===3', 90000)
    await wait('frame().complete && el("message").textContent==="Vault restored"', 25000)
    assert.equal(await evaluate('document.querySelectorAll("#gems .lit").length'), 3)
    await shot('finish')
    await click('again')
    await wait('!frame().complete && frame().detail.collected===0 && el("overlay").hidden')
    assert.equal(await evaluate('el("scene").getContext("webgl2").getError()'), 0)
    assert.deepEqual(errors, [])
    assert.deepEqual(requests, [url])
    console.log('Context recovery, all pickups, gate, escape, play again and offline isolation passed')
} finally {
    clearTimeout(timeout)
    chrome.kill()
    await stopped
    rmSync(directory, {recursive: true, force: true})
}
