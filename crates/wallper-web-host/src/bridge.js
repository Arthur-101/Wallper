(() => {
  if (window.wallper) return;

  const initId = __WALLPER_INIT_ID__;
  const initParams = __WALLPER_INIT_PARAMS__;
  const initStaticCamera = __WALLPER_INIT_STATIC_CAMERA__;

  const listeners = {
    mouse: new Set(),
    click: new Set(),
    params: new Set(),
    audio: new Set(),
    media: new Set(),
    camera: new Set(),
    pause: new Set(),
  };

  const state = {
    id: initId,
    params: Object.assign({}, initParams),
    mouse: { x: 0.5, y: 0.5, down: false, hoveringDesktop: false },
    media: { title: '', artist: '', playing: false, coverDataUrl: null },
    staticCamera: Boolean(initStaticCamera),
    paused: false,
    pauseReason: null,
  };

  function subscribe(set, cb) {
    if (typeof cb !== 'function') return () => {};
    set.add(cb);
    return () => set.delete(cb);
  }

  function handleHostEvent(msg) {
    if (!msg || typeof msg !== 'object') return;
    switch (msg.type) {
      case 'pointer': {
        state.mouse.x = Number(msg.x ?? 0.5);
        state.mouse.y = Number(msg.y ?? 0.5);
        state.mouse.down = Boolean(msg.down);
        state.mouse.hoveringDesktop = Boolean(msg.hoveringDesktop);
        const snap = {
          x: state.mouse.x,
          y: state.mouse.y,
          down: state.mouse.down,
          hoveringDesktop: state.mouse.hoveringDesktop,
        };
        for (const cb of listeners.mouse) {
          try { cb(snap); } catch (_) {}
        }
        break;
      }
      case 'click': {
        const snap = {
          x: Number(msg.x ?? state.mouse.x),
          y: Number(msg.y ?? state.mouse.y),
          button: msg.button === 'right' ? 'right' : 'left',
        };
        for (const cb of listeners.click) {
          try { cb(snap); } catch (_) {}
        }
        break;
      }
      case 'params': {
        if (msg.params && typeof msg.params === 'object') {
          state.params = Object.assign({}, state.params, msg.params);
          const snap = Object.assign({}, state.params);
          for (const cb of listeners.params) {
            try { cb(snap); } catch (_) {}
          }
        }
        break;
      }
      case 'audio': {
        const snap = {
          rms: Number(msg.rms ?? 0),
          bass: Number(msg.bass ?? 0),
          mid: Number(msg.mid ?? 0),
          treble: Number(msg.treble ?? 0),
          bins: Array.isArray(msg.bins) ? msg.bins : new Array(16).fill(0),
        };
        for (const cb of listeners.audio) {
          try { cb(snap); } catch (_) {}
        }
        break;
      }
      case 'media': {
        state.media = {
          title: String(msg.title ?? ''),
          artist: String(msg.artist ?? ''),
          playing: Boolean(msg.playing),
          coverDataUrl: msg.coverDataUrl || null,
        };
        const snap = Object.assign({}, state.media);
        for (const cb of listeners.media) {
          try { cb(snap); } catch (_) {}
        }
        break;
      }
      case 'camera_setting': {
        state.staticCamera = Boolean(msg.staticCamera);
        for (const cb of listeners.camera) {
          try { cb(state.staticCamera); } catch (_) {}
        }
        break;
      }
      case 'pause': {
        state.paused = Boolean(msg.paused);
        state.pauseReason = msg.reason ?? null;
        try {
          window.dispatchEvent(new CustomEvent('wallper:pause', {
            detail: { paused: state.paused, reason: state.pauseReason }
          }));
        } catch (_) {}
        for (const cb of listeners.pause) {
          try { cb(state.paused, state.pauseReason); } catch (_) {}
        }
        break;
      }
    }
  }

  Object.defineProperty(window, 'wallper', {
    configurable: false,
    enumerable: true,
    value: Object.freeze({
      get id() { return state.id; },
      get params() { return Object.assign({}, state.params); },
      get mouse() { return Object.assign({}, state.mouse); },
      get media() { return Object.assign({}, state.media); },
      get staticCamera() { return state.staticCamera; },
      get paused() { return state.paused; },
      onMouseMove: (cb) => subscribe(listeners.mouse, cb),
      onClick: (cb) => subscribe(listeners.click, cb),
      onParamsChange: (cb) => subscribe(listeners.params, cb),
      onAudio: (cb) => subscribe(listeners.audio, cb),
      onMedia: (cb) => subscribe(listeners.media, cb),
      onCameraSetting: (cb) => subscribe(listeners.camera, cb),
      onPause: (cb) => subscribe(listeners.pause, cb),
      setParam(key, val) {
        state.params[key] = val;
        if (window.chrome && window.chrome.webview) {
          try {
            window.chrome.webview.postMessage({ type: 'set_param', key, value: val });
          } catch (_) {}
        } else if (
          window.webkit &&
          window.webkit.messageHandlers &&
          window.webkit.messageHandlers.wallper
        ) {
          try {
            window.webkit.messageHandlers.wallper.postMessage({
              type: 'set_param',
              key,
              value: val,
            });
          } catch (_) {}
        }
      },
    }),
  });

  // Entry point for native WKWebView host on macOS.
  window.__wallperHostReceive = handleHostEvent;

  if (window.chrome && window.chrome.webview) {
    window.chrome.webview.addEventListener('message', (event) => {
      handleHostEvent(event.data);
    });
  }
})();
