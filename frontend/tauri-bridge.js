(() => {
  const API = location.origin;
  const get = async (path,signal) => {
    const response = await fetch(`${API}${path}`, { cache: 'no-store',signal });
    if (!response.ok) {
      const error = new Error(await response.text());
      error.status = response.status;
      throw error;
    }
    return response.json();
  };
  const send = async (path, method = 'POST', body, signal) => {
    const response = await fetch(`${API}${path}`, {
      method, signal,
      headers: body === undefined ? undefined : { 'content-type': 'application/json' },
      body: body === undefined ? undefined : JSON.stringify(body),
    });
    if (!response.ok) throw new Error(await response.text());
    const text = await response.text();
    return text ? JSON.parse(text) : null;
  };
  const runtimeLogs = async () => {
    const result = await get('/api/logs');
    const entries = (result.logs ?? []).map(line => {
      const match = line.match(/^\[(stdout|stderr)\] (.*)$/);
      return [match?.[1] ?? 'info', match?.[2] ?? line];
    });
    return { meow: entries };
  };
  // Windows owns the child independently of the disposable WebView. Browser
  // clients of the headless manager still start it on their first request.
  let startup = window.__MEOW_DESKTOP__ ? Promise.resolve() : send('/api/core/start').catch(error => console.warn('[Meow] 启动失败', error));
  const coreGet = async (path,signal) => {
    await startup;
    return get(path,signal);
  };
  const restartCore = async () => {
    const pending = send('/api/core/reload');
    startup = pending.catch(() => {});
    return pending;
  };

  const capabilities = proxy => ({
    type: proxy.type ?? 'Unknown',
    history: proxy.history ?? [],
    udp: !!proxy.udp,
    xudp: !!proxy.xudp,
    tfo: !!proxy.tfo,
    mptcp: !!proxy.mptcp,
    smux: !!proxy.smux,
  });
  const groupsView = async () => {
    // Meow includes the groups and their members in the same /proxies snapshot.
    const { proxies } = await coreGet('/api/core/proxies');
    if (!proxies || typeof proxies !== 'object') throw new Error('Meow 未返回代理信息');
    const records = Object.create(null);
    const groupNames = new Set();
    for (const [name, proxy] of Object.entries(proxies)) {
      if (Array.isArray(proxy.all)) {
        groupNames.add(name);
      } else {
        records[name] = {
          recordId: name, name, ...capabilities(proxy),
          source: { kind: 'core', proxyName: name },
        };
      }
    }
    const groups = [];
    let global = null;
    for (const name of groupNames) {
      const proxy = proxies[name];
      const names = proxy.all.map(node => typeof node === 'string' ? node : node?.name).filter(Boolean);
      const now = proxy.now || null;
      if (now && !names.includes(now)) names.push(now);
      const members = names.map(name => {
        if (groupNames.has(name)) return { kind: 'group', name };
        if (!records[name]) return { kind: 'unresolved', name };
        return { kind: 'node', name, recordId: name };
      });
      const group = {
        name, ...capabilities(proxy), now, members,
        fixed: proxy.fixed || null, hidden: !!proxy.hidden,
        icon: proxy.icon || null, testUrl: proxy.testUrl || null,
      };
      if (name === 'GLOBAL') global = group;
      else groups.push(group);
    }
    return {
      schemaVersion: 1, orderSource: 'runtime', providerState: 'ready',
      global, direct: records.DIRECT ? 'DIRECT' : null, groups, records,
      standalone: Object.keys(records), providers: [],
    };
  };
  const subscriptionName = url => {
    try { return new URL(url).hostname || '远程订阅'; }
    catch { return '远程订阅'; }
  };
  const profileList = async () => {
    const result = await get('/api/profiles');
    const items = (result.items ?? []).map((profile, index) => ({
      ...profile, index: String(index),
      // Previously imported subscriptions may have the entire token URL as their title.
      name: /^https?:\/\//i.test(profile.name) ? subscriptionName(profile.name) : profile.name,
    }));
    const current = result.current ?? items[0]?.uid ?? null;
    return { current, items };
  };
  const activateProfile = async uid => {
    await startup;
    await send(`/api/profiles/${encodeURIComponent(uid)}/activate`);
    emit('verge://refresh-clash-config');
  };
  const commands = {
    'plugin:event|listen': ({ event, handler }) => register(event, handler),
    'plugin:event|unlisten': ({ event, eventId }) => unregister(event, eventId),
    'plugin:event|emit': ({ event, payload }) => emit(event, payload),
    'plugin:event|emit_to': ({ event, payload }) => emit(event, payload),
    get_embedded_server_port: async () => Number(location.port)||9090,
    get_app_dir: async () => API,
    get_system_hostname: async () => location.hostname || 'localhost',
    get_runtime_state: async ({overview=false,logs=false,since,sample=false}={}) => {
      const query = new URLSearchParams();
      if (overview) query.set('overview','true');
      if (overview && sample) query.set('sample','true');
      if (logs) {
        query.set('logs','true');
        if (since != null) query.set('since',String(since));
      }
      const s = await coreGet('/api/ui/runtime' + (query.toString() ? '?' + query : ''));
      return {
        protected:!!s.protected, disconnected:!!s.disconnected, restoreError:s.restoreError, proxy:s.proxy, accelerator:s.accelerator??{mode:'off',active:false,error:null}, traffic:s.traffic, logs:s.logs, revision:s.revision, append:s.append, retained:s.retained,
        core: s.core, coreHealthy: s.healthy, compatWarning:s.compatWarning, mode: s.healthy ? 'Sidecar' : 'NotRunning',
        coreFailure: s.error ? { kind: 'startFailed', detail: s.error } : null,
        service: 'unavailable', serviceUnavailableReason: null, pendingAction: null,
        sidecarAllowed: true, isAdmin: !!s.admin, opInFlight: s.core === 'starting',
        serviceUsable: false, tunCapable: s.healthy, serviceNeedsAttention: false,
      };
    },
    'plugin:mihomo|get_base_config': async () => {
      const c = await get('/api/clash-info');
      return {
        port: c.port, mixedPort: c.mixed_port, socksPort: c.socks_port,
        redirPort: c.redir_port, tproxyPort: c.tproxy_port, allowLan: c.allow_lan,
        bindAddress: c.bind_address, mode: c.mode, logLevel: c.log_level, ipv6: c.ipv6,
      };
    },
    'plugin:mihomo|get_version': async () => {
      // Meow reports API compatibility with meta=true, which Verge labels as Mihomo.
      const { version } = await coreGet('/version');
      return { version: `Meow ${version}`, meta: false };
    },
    'plugin:mihomo|get_rules': () => coreGet('/api/core/rules'),
    'plugin:mihomo|delay_proxy_by_name': async ({proxyName, testUrl, timeout, signal, expected}) => {
      const query = new URLSearchParams();
      if (testUrl) query.set('url', testUrl);
      if (expected) query.set('expected', expected);
      if (timeout) query.set('timeout', timeout);
      try {
        return await coreGet(`/api/core/proxies/${encodeURIComponent(proxyName)}/delay?${query}`,signal);
      } catch (error) {
        // Verge retries a timeout once and renders it as a timeout instead of a blank cell.
        if (error.status === 408 || error.status === 504) return { delay: 0 };
        throw error;
      }
    },
    get_clash_info: async () => { const c=await get('/api/clash-info'); return {mixed_port:c.mixed_port??c.port??7890,port:c.port??7890,socks_port:c.socks_port??7891,server:c.external_controller??'127.0.0.1:9091',secret:c.secret??null}; },
    get_clash_mode: async () => (await get('/api/clash-info')).mode ?? 'rule',
    get_runtime_config: async () => get('/v1/config'),
    get_runtime_yaml: async () => { const response=await fetch(`${API}/api/runtime/yaml`); if(!response.ok) throw new Error(await response.text()); return response.text(); },
    get_runtime_logs: runtimeLogs,
    get_clash_logs: async () => (await get('/api/logs')).logs ?? [],
    get_proxy_view: groupsView,
    get_profiles: profileList,
    get_verge_config: async () => {
      const preferences = JSON.parse(localStorage.getItem('meow-verge-config') || '{"language":"zh-CN","theme":"light"}');
      const tun = await coreGet('/api/core/tun');
      return { ...preferences, enable_tun_mode: tun.enable, enable_system_proxy: (await get("/api/system-proxy")).managed };
    },
    patch_verge_config: async ({payload = {}}) => {
      const {enable_tun_mode, enable_system_proxy, ...preferences} = payload;
      if (typeof enable_system_proxy === "boolean") {
        await startup;
        await send("/api/system-proxy",enable_system_proxy ? "POST" : "DELETE");
      }
      if (typeof enable_tun_mode === 'boolean') {
        await startup;
        try {
          const status = await get('/api/core/tun');
          if (status.enable !== enable_tun_mode) {
            await send('/api/core/tun','PUT',{enable:enable_tun_mode});
          }
        } catch (error) {
          window.alert(error.message);
          throw error;
        } finally {
          setTimeout(() => emit('verge://refresh-verge-config'), 0);
        }
      }
      const saved = JSON.parse(localStorage.getItem('meow-verge-config') || '{}');
      delete saved.enable_tun_mode; delete saved.enable_system_proxy;
      localStorage.setItem('meow-verge-config', JSON.stringify({...saved, ...preferences}));
      return null;
    },
    get_sys_proxy: async () => { const p=await get('/api/system-proxy'); return {enable:!!p.enabled,url:p.server??''}; },
    get_auto_proxy: async () => ({enable:!!(await get('/api/system-proxy')).pac,url:''}),
    get_system_info: async () => ({os:'windows',arch:'x86_64',version:navigator.userAgent}),
    get_system_hostname: async () => location.hostname || 'localhost',
    get_network_interfaces: async () => [],
    get_network_interfaces_info: async () => [],
    get_app_dir: async () => API,
    get_app_uptime: async () => Math.round(performance.now()),
    restart_core: restartCore,
    patch_clash_mode: async ({payload}) => { const c=await get('/v1/config'); c.mode=payload; return send('/v1/config','POST',c); },
    patch_clash_config: async ({payload}) => {
      const config = await get('/v1/config');
      const next = {...config,...payload};
      if (payload.tun) {
        next.tun = {...config.tun,...payload.tun};
        if (next.tun.stack === 'mips') next.tun.stack = 'system';
      }
      const result = await send('/v1/config','POST',next);
      emit('verge://refresh-clash-config');
      return result;
    },
    switch_proxy_node: async ({groupName, proxyName, unfix = false}) => {
      await startup;
      await send(`/api/core/groups/${encodeURIComponent(groupName)}/select`, 'PUT', {name: proxyName, unfix});
      emit('verge://refresh-proxy-config');
    },
    import_profile: async ({url,option}) => send('/api/profiles','POST',{url,name:subscriptionName(url),option}),
    create_profile: async ({item,fileData}) => send('/api/profiles','POST',{name:item?.name||'导入配置',url:item?.url,content:fileData}),
    view_profile: async ({index}) => { const p=(await profileList()).items[Number(index)]; if (p) await activateProfile(p.uid); return null; },
    read_profile_file: async ({index}) => { const p=(await profileList()).items[Number(index)]; if(!p?.uid) return ''; const r=await fetch(`${API}/api/profiles/${encodeURIComponent(p.uid)}/content`); if(!r.ok) throw new Error(await r.text()); return r.text(); },
    save_profile_file: async ({index,fileData}) => { const p=(await profileList()).items.find(x=>x.index===String(index)) ?? (await profileList()).items[Number(index)]; return p ? send('/api/profiles/save','POST',{uid:p.uid,file_data:fileData}) : {status:'invalid',errors:['找不到指定配置']}; },
    enhance_profiles: async () => ({status:'valid',errors:[]}),
    patch_profiles_config: async ({profiles}) => { if(profiles?.current) { const p=(await profileList()).items.find(x=>x.uid===profiles.current); if(p) await activateProfile(p.uid); } return {status:'valid',errors:[]}; },
    reorder_profile: async ({activeId,overId}) => { const items=(await profileList()).items; const active=items.find(x=>x.uid===activeId||x.index===String(activeId)); const over=items.find(x=>x.uid===overId||x.index===String(overId)); return active&&over ? send('/api/profiles/reorder','PUT',{active_id:active.uid,over_id:over.uid}) : null; },
    update_profile: async ({index,option}) => { const items=(await profileList()).items; const p=items.find(x=>x.uid===index||x.index===String(index)); if(!p) throw new Error('找不到指定配置'); if(p.type!=='remote') throw new Error('此配置未保存订阅链接，无法更新'); return send(`/api/profiles/${encodeURIComponent(p.uid)}/update`,'POST',{option}); },
    patch_profile: async ({index,profile}) => { const items=(await profileList()).items; const p=items.find(x=>x.uid===index||x.index===String(index)); if(!p) throw new Error('找不到指定配置'); return send(`/api/profiles/${encodeURIComponent(p.uid)}`,'PATCH',{name:profile?.name,url:profile?.url,option:profile?.option}); },
    delete_profile: async ({index}) => { const p=(await profileList()).items.find(x=>x.uid===index||x.index===String(index)); return p ? send(`/api/profiles/${encodeURIComponent(p.uid)}`,'DELETE') : null; },
    get_core_startup_error: async () => { const s=await coreGet('/api/state'); return s.error?{kind:'startFailed',detail:s.error}:null; },
    get_pending_failures: async () => [],
    get_sidecar_failure: async () => null,
    take_core_fallback_notice: async () => false,
    take_dns_override_notice: async () => false,
    take_service_fallback_notice: async () => null,
    take_service_repair_notice: async () => false,
    take_service_owner_notice: async () => null,
    take_discarded_keys_notice: async () => null,
  };
  const invoke=async (command,args={}) => {
    if(commands[command]) return commands[command](args);
    const direct={get_clash_proxies:'/api/core/proxies',get_clash_rules:'/api/core/rules',get_clash_connections:'/api/core/connections',get_clash_traffic:'/api/core/traffic'}[command];
    if(direct) return coreGet(direct);
    console.info('[Meow bridge] unsupported Verge command:',command);
    throw new Error(`Meow 尚未实现 Verge 命令：${command}`);
  };
  const eventListeners = new Map();
  let nextListener = 0;
  const register = (event, handler) => {
    if (!eventListeners.has(event)) eventListeners.set(event, new Map());
    const id = ++nextListener;
    eventListeners.get(event).set(id, handler);
    return id;
  };
  const unregister = (event, id) => {
    const listeners = eventListeners.get(event);
    listeners?.delete(id);
    if (!listeners?.size) eventListeners.delete(event);
  };
  const listen = async (event, handler) => {
    const id = register(event, handler);
    return () => unregister(event, id);
  };
  const emit = (event, payload) => {
    eventListeners.get(event)?.forEach((handler, id) => handler({event, id, payload}));
  };
  const invokeWithArgs=(command,args)=>invoke(command,args);
  const tauri={
    core:{invoke:invokeWithArgs,transformCallback:callback=>callback,convertFileSrc:path=>path},
    event:{listen,once:async(event,handler)=>{let off;off=await listen(event,e=>{off?.();handler(e);});return off;},emit:async(event,payload)=>emit(event,payload)},
    window:{getCurrentWindow:()=>({label:'main',isMaximized:async()=>false,isFullscreen:async()=>false,setTitle:async()=>{},minimize:async()=>{},maximize:async()=>{},unmaximize:async()=>{},close:async()=>{},startDragging:async()=>{},onResized:async()=>()=>{},onMoved:async()=>()=>{},onFocusChanged:async()=>()=>{},onCloseRequested:async()=>()=>{}})},
    webview:{getCurrentWebview:()=>({label:'main',setZoom:async()=>{},setAutoResize:async()=>{},onDragDropEvent:async()=>()=>{}})},
    dpi:{LogicalSize:class{constructor(width,height){this.width=width;this.height=height;}},LogicalPosition:class{constructor(x,y){this.x=x;this.y=y;}}},
    path:{appDataDir:async()=>'',appConfigDir:async()=>'',appLogDir:async()=>'',join:async(...parts)=>parts.join('/')},
    clipboard:{readText:async()=>navigator.clipboard?.readText()??'',writeText:async text=>navigator.clipboard?.writeText(text)},
    dialog:{open:async()=>null,save:async()=>null,message:async()=>{},ask:async()=>false},
    notification:{isPermissionGranted:async()=>false,requestPermission:async()=>'denied',sendNotification:()=>{}},
    process:{exit:()=>{},relaunch:async()=>{}},
    fs:{readTextFile:async()=>'',writeTextFile:async()=>{},exists:async()=>false,mkdir:async()=>{},readDir:async()=>[]},
  };
  window.__TAURI__=tauri;
  window.__TAURI_INTERNALS__={invoke:invokeWithArgs,transformCallback:callback=>callback,convertFileSrc:path=>path,metadata:{currentWindow:{label:'main'},currentWebview:{label:'main'}},plugins:{}};
  window.__TAURI_EVENT_PLUGIN__={emit};
  window.__TAURI_EVENT_PLUGIN_INTERNALS__={unregisterListener:unregister};
  window.__MEOW__={invoke,get,send};
})();


