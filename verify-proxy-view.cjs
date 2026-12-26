// Run after package.bat with Node 20+. Uses only loopback and an isolated configuration.
// node verify-proxy-view.cjs [directory containing clash-meow.exe and meow.exe]
const assert = require('node:assert/strict');
const { spawn } = require('node:child_process');
const { once } = require('node:events');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');
const { setTimeout: delay } = require('node:timers/promises');
const vm = require('node:vm');

const directory = path.resolve(__dirname, process.argv[2] || 'clash-meow-windows-x64');

async function unusedPort(port = 0) {
  const server = net.createServer().listen(port, '127.0.0.1');
  await once(server, 'listening');
  const address = server.address();
  await new Promise(resolve => server.close(resolve));
  return address.port;
}

async function verify() {
  const managerPort = await unusedPort(Number(process.env.MEOW_TEST_PORT || 0));
  const origin = 'http://127.0.0.1:' + managerPort;
  const controller = '127.0.0.1:' + await unusedPort();
  const mixedPort = await unusedPort();
  const exe = path.join(directory, 'clash-meow.exe');
  fs.accessSync(exe);
  fs.accessSync(path.join(directory, 'meow.exe'));
  const temp = fs.realpathSync(os.tmpdir());
  const cwd = fs.mkdtempSync(path.join(temp, 'meow-proxy-test-'));
  const config = path.join(cwd, 'config.yaml');
  const yaml = `mixed-port: ${mixedPort}
mode: rule
allow-lan: false
external-controller: ${controller}
secret: local-test
proxies:
  - { name: A, type: socks5, server: 127.0.0.1, port: 10001 }
  - { name: B, type: socks5, server: 127.0.0.1, port: 10002 }
proxy-groups:
  - { name: "选 择+", type: select, proxies: [A, B, DIRECT] }
  - { name: "外层", type: select, proxies: ["选 择+", DIRECT] }
  - { name: "自动", type: url-test, proxies: [A, B], url: "${origin}/health", interval: 300 }
rules: ["MATCH,DIRECT"]
`;
  fs.writeFileSync(config, yaml);
  const app = spawn(exe, ['--headless', '--api-port', String(managerPort), '--config', config], { cwd, windowsHide: true, stdio: 'ignore', env: {...process.env, LOCALAPPDATA: cwd} });
  let owned = false;
  try {
    for (let i = 0; i < 80 && app.exitCode === null; i++) {
      const response = await fetch(origin + '/api/state', {signal: AbortSignal.timeout(1000)}).catch(() => null);
      if (response?.ok) {
        const state = await response.json();
        assert.equal(state['external-controller'], controller);
        assert.equal(state.core, 'stopped');
        owned = true;
        break;
      }
      await delay(100);
    }
    assert.ok(owned, 'Test manager did not start');
    const window = {};
    let starts = 0;
    const bridge = await (await fetch(origin + '/tauri-bridge.js')).text();
    vm.runInNewContext(bridge, {
      window, location: { origin }, console, URLSearchParams, URL,
      fetch(url, options) {
        assert.equal(new URL(url).origin, origin);
        if (url === origin + '/api/core/start') starts++;
        return fetch(url, { ...options, signal: AbortSignal.timeout(35000) });
      },
    });
    const { invoke, send } = window.__MEOW__;
    const [view, runtime] = await Promise.all([invoke('get_proxy_view'), invoke('get_runtime_state')]);
    assert.equal(starts, 1);
    assert.equal(runtime.coreHealthy, true);
    if(process.argv.includes('--snapshot')){
      const url='http://'+controller+'/version';
      const denied=await fetch(url,{headers:{'x-meow-snapshot':'connections'}});
      assert.equal(denied.status,401);assert.equal(denied.headers.has('x-meow-snapshot'),false);
      const normal=await fetch(url,{headers:{authorization:'Bearer local-test'}});
      assert.equal(normal.headers.has('x-meow-snapshot'),false);
      assert.ok((await normal.json()).version);
      const summary=await fetch(url,{headers:{authorization:'Bearer local-test','x-meow-snapshot':'summary'}});
      assert.equal(summary.headers.get('x-meow-snapshot'),'1');
      assert.deepEqual(Object.keys(await summary.json()).sort(),['connectionCount','downloadTotal','uploadTotal']);
      console.log('PASS authenticated summary and normal controller compatibility');
    }
    const runtimeConfig = await invoke('get_runtime_config');
    assert.equal(runtimeConfig['unified-delay'], true);
    assert.equal(runtimeConfig['tcp-concurrent'], true);
    assert.equal(runtimeConfig['vision-preconnect'], true);
    const options = ['vision-preconnect', 'unified-delay', 'tcp-concurrent'];
    await invoke('patch_clash_config', {payload: Object.fromEntries(options.map(k=>[k,false]))});
    assert.equal((await invoke('get_runtime_config'))['vision-preconnect'], false);
    assert.equal(runtimeConfig.tun['auto-route'], true);
    assert.equal((await send('/api/core/tun', 'PUT', {enable:false})).enable, false);
    // An unelevated manager can activate a real TUN via the installed service.
    // Only inspect its state here. Dedicated adapter tests cover activation.
    const service=await window.__MEOW__.get('/api/tun-service');
    assert.equal(service.admin,runtime.isAdmin);
    assert.equal(typeof service.running,'boolean');
    assert(!service.running||service.installed);
    assert.equal(view.schemaVersion, 1);
    assert.equal(view.global.name, 'GLOBAL');
    assert.equal(view.groups.length, 3);
    assert.equal(view.groups.find(g => g.name === '外层').members[0].kind, 'group');
    let refreshes = 0;
    const unlisten = await window.__TAURI__.event.listen('verge://refresh-proxy-config', () => refreshes++);
    await invoke('switch_proxy_node', { groupName: '选 择+', proxyName: 'B' });
    assert.equal(refreshes, 1);
    unlisten();
    assert.equal((await invoke('get_proxy_view')).groups.find(g => g.name === '选 择+').now, 'B');
    const chosen=async name=>window.__MEOW__.get('/api/core/groups/'+encodeURIComponent(name)+'/selection');
    const manual=await chosen('选 择+');
    assert.equal(manual.now,'B');assert.deepEqual(Object.keys(manual).sort(),['fixed','now']);
    const selection = { groupName: '自动', proxyName: 'A' };
    await invoke('switch_proxy_node', selection);
    assert.equal((await invoke('get_proxy_view')).groups.find(g => g.name === '自动').fixed, 'A');
    assert.equal((await chosen('自动')).fixed,'A');
    await invoke('switch_proxy_node', { ...selection, unfix: true });
    assert.equal((await chosen('自动')).fixed,null);
    assert.equal((await invoke('get_proxy_view')).groups.find(g => g.name === '自动').fixed, null);
    const stalled = net.createServer(socket => socket.setTimeout(1500, () => socket.destroy())).listen(0, '127.0.0.1');
    await once(stalled, 'listening');
    try {
      const testUrl = `http://127.0.0.1:${stalled.address().port}/slow`;
      const result = await fetch(origin + '/api/core/proxies/DIRECT/delay?' + new URLSearchParams({ url: testUrl, timeout: 200 }));
      assert.equal(result.status, 504);
      const sample = await invoke('plugin:mihomo|delay_proxy_by_name', { proxyName: 'DIRECT', testUrl, timeout: 200 });
      assert.equal(sample.delay, 0);
    } finally {
      stalled.close();
    }
    for (let i = 0; i < 3; i++) {
      const reloaded = await invoke('restart_core');
      assert.equal(reloaded.healthy, true);
      assert.equal((await invoke('get_proxy_view')).groups.length, 3);
      if(process.argv.includes('--snapshot')){
        const after=await invoke('get_runtime_state',{overview:true});
        assert.equal(after.coreHealthy,true);
        assert.equal(typeof after.traffic.connectionCount,'number');
        const list=await (await fetch(origin+'/api/ui/connections')).json();
        assert.ok(Array.isArray(list.connections));
      }
    }
    const other = await send('/api/profiles', 'POST', {
      content: yaml.replaceAll('外层', '另一组').replace('secret: local-test', ''), name: '第二份配置',
    });
    await invoke('patch_profiles_config', { profiles: { current: other.id.id } });
    assert.ok((await invoke('get_proxy_view')).groups.some(g => g.name === '另一组'));
    assert.equal((await invoke('get_runtime_config'))['vision-preconnect'], false);
    const afterSwitch = await invoke('get_runtime_config');
    for(const key of options) assert.equal(afterSwitch[key],false,key);
    await invoke('patch_clash_config', {payload: Object.fromEntries(options.map(k=>[k,true]))});
    const restored = await invoke('get_runtime_config');
    for(const key of options) assert.equal(restored[key],true,key);
    await send('/api/core/stop');
    await assert.rejects(invoke('get_proxy_view'), /核心未运行/);
    assert.equal(starts, 1);
    assert.equal((await invoke('get_runtime_state')).coreHealthy, false);
    console.log('PASS startup, authentication, nested groups, selection refresh, pin/unpin, delay timeout, restart, profile switch, all three connection preferences and stop');
  } finally {
    if (app.exitCode === null) {
      if (owned) await fetch(origin + '/api/core/stop', {method: 'POST', signal: AbortSignal.timeout(3000)}).catch(() => {});
      const exited = once(app, 'exit');
      app.kill();
      await exited;
    }
    const resolved = fs.realpathSync(cwd);
    if (path.dirname(resolved) === temp && path.basename(resolved).startsWith('meow-proxy-test-')) {
      fs.rmSync(resolved, { recursive: true, force: true, maxRetries: 3 });
    }
  }
}
verify().catch(error => { console.error(error); process.exitCode = 1; });
