(() => {
  'use strict';

  const canvas = document.getElementById('scene');
  const hintPill = document.getElementById('hint-pill');
  const gl = canvas.getContext('webgl2', {
    alpha: false,
    antialias: true,
    powerPreference: 'low-power',
    preserveDrawingBuffer: false,
  });

  if (!gl) {
    return;
  }

  // Fallback bridge when previewed directly in browser outside wallper-web-host
  const bridge = window.wallper || (() => {
    const mouse = { x: 0.5, y: 0.5, down: false, hoveringDesktop: true };
    const mCbs = new Set();
    const cCbs = new Set();
    const params = {
      mood: 'golden_hour',
      curtains_open: true,
      desk_lamp: true,
      shelf_led: 'auto',
      screen_display: 'clock_and_music',
      clock_24h: false,
      audio_reactive: true,
      static_camera: false,
      parallax_strength: 0.65,
      cozy_glow: 0.78,
    };
    window.addEventListener('pointermove', (e) => {
      mouse.x = e.clientX / Math.max(window.innerWidth, 1);
      mouse.y = e.clientY / Math.max(window.innerHeight, 1);
      for (const cb of mCbs) cb({ ...mouse });
    });
    window.addEventListener('click', (e) => {
      const click = {
        x: e.clientX / Math.max(window.innerWidth, 1),
        y: e.clientY / Math.max(window.innerHeight, 1),
        button: 'left',
      };
      for (const cb of cCbs) cb(click);
    });
    return {
      params,
      mouse,
      media: { title: '', artist: '', playing: false, coverDataUrl: null },
      staticCamera: false,
      onMouseMove: (cb) => { mCbs.add(cb); return () => mCbs.delete(cb); },
      onClick: (cb) => { cCbs.add(cb); return () => cCbs.delete(cb); },
      onParamsChange: () => () => {},
      onAudio: () => () => {},
      onMedia: () => () => {},
      onCameraSetting: () => () => {},
      onPause: () => () => {},
      setParam: (k, v) => { params[k] = v; },
    };
  })();

  const SHELF_LED_ORDER = [
    'auto',
    'warm_amber',
    'sunset_coral',
    'sakura_rose',
    'violet_neon',
    'ice_cyan',
    'soft_mint',
    'warm_white',
    'off',
  ];
  const SHELF_LED_COLORS = {
    warm_amber:   [1.00, 0.62, 0.24],
    sunset_coral: [1.00, 0.36, 0.30],
    sakura_rose:  [0.98, 0.38, 0.68],
    violet_neon:  [0.70, 0.36, 1.00],
    ice_cyan:     [0.24, 0.84, 1.00],
    soft_mint:    [0.26, 0.92, 0.62],
    warm_white:   [0.98, 0.95, 0.88],
  };
  function normalizeShelfLed(v) {
    if (v === false || v === 'false' || v === 'off') return 'off';
    if (v === true || v === 'true' || v === undefined || v === null || v === '') return 'auto';
    const s = String(v);
    return SHELF_LED_ORDER.includes(s) ? s : 'auto';
  }

  // ── Live Reactive State ───────────────────────────────────────────────────
  const state = {
    mood: String(bridge.params.mood || 'golden_hour'),
    curtainsOpen: bridge.params.curtains_open !== false,
    curtainAnim: bridge.params.curtains_open !== false ? 1.0 : 0.0,
    deskLamp: bridge.params.desk_lamp !== false,
    lampAnim: bridge.params.desk_lamp !== false ? 1.0 : 0.0,
    shelfLedMode: normalizeShelfLed(bridge.params.shelf_led),
    ledAnim: normalizeShelfLed(bridge.params.shelf_led) !== 'off' ? 1.0 : 0.0,
    ledColAnim: null,
    screenDisplay: String(bridge.params.screen_display || 'clock_and_music'),
    clock24h: Boolean(bridge.params.clock_24h),
    audioReactive: bridge.params.audio_reactive !== false,
    paramStaticCam: Boolean(bridge.params.static_camera),
    globalStaticCam: Boolean(bridge.staticCamera),
    parallaxStrength: Number(bridge.params.parallax_strength ?? 0.65),
    cozyGlow: Number(bridge.params.cozy_glow ?? 0.78),
    mouseX: 0.5,
    mouseY: 0.5,
    smoothMouseX: 0.5,
    smoothMouseY: 0.5,
    hovering: false,
    hoveredTarget: null,
    paused: Boolean(bridge.paused),
    audio: { rms: 0, bass: 0, mid: 0, treble: 0, bins: new Array(16).fill(0) },
    media: bridge.media || { title: '', artist: '', playing: false, coverDataUrl: null },
    steamBoost: 0,
    time: 0,
  };

  let coverImg = null;
  let coverUrlLoaded = null;

  function loadCoverArt(url) {
    if (url === coverUrlLoaded) return;
    coverUrlLoaded = url || null;
    if (!url) {
      coverImg = null;
      return;
    }
    const img = new Image();
    img.onload = () => {
      if (coverUrlLoaded === url) coverImg = img;
    };
    img.onerror = () => {
      if (coverUrlLoaded === url) coverImg = null;
    };
    img.src = url;
  }
  loadCoverArt(state.media.coverDataUrl);

  function applyParams(p) {
    if (!p) return;
    if (p.mood !== undefined) state.mood = String(p.mood);
    if (p.curtains_open !== undefined) state.curtainsOpen = Boolean(p.curtains_open);
    if (p.desk_lamp !== undefined) state.deskLamp = Boolean(p.desk_lamp);
    if (p.shelf_led !== undefined) state.shelfLedMode = normalizeShelfLed(p.shelf_led);
    if (p.screen_display !== undefined) state.screenDisplay = String(p.screen_display);
    if (p.clock_24h !== undefined) state.clock24h = Boolean(p.clock_24h);
    if (p.audio_reactive !== undefined) state.audioReactive = Boolean(p.audio_reactive);
    if (p.static_camera !== undefined) state.paramStaticCam = Boolean(p.static_camera);
    if (p.parallax_strength !== undefined) state.parallaxStrength = Number(p.parallax_strength);
    if (p.cozy_glow !== undefined) state.cozyGlow = Number(p.cozy_glow);
  }

  bridge.onParamsChange(applyParams);
  bridge.onMouseMove((m) => {
    state.mouseX = m.x;
    state.mouseY = m.y;
    state.hovering = Boolean(m.hoveringDesktop);
  });
  bridge.onAudio((a) => {
    state.audio = a;
  });
  bridge.onMedia((m) => {
    state.media = m || { title: '', artist: '', playing: false, coverDataUrl: null };
    loadCoverArt(state.media.coverDataUrl);
  });
  bridge.onCameraSetting((locked) => {
    state.globalStaticCam = Boolean(locked);
  });

  // ── Matrix Math Helpers ───────────────────────────────────────────────────
  const mat4 = {
    create: () => new Float32Array(16),
    identity: (out) => {
      out.fill(0);
      out[0] = out[5] = out[10] = out[15] = 1;
      return out;
    },
    perspective: (out, fovy, aspect, near, far) => {
      const f = 1.0 / Math.tan(fovy / 2);
      const nf = 1 / (near - far);
      out.fill(0);
      out[0] = f / aspect;
      out[5] = f;
      out[10] = (far + near) * nf;
      out[11] = -1;
      out[14] = 2 * far * near * nf;
      return out;
    },
    lookAt: (out, eye, center, up) => {
      let zx = eye[0] - center[0];
      let zy = eye[1] - center[1];
      let zz = eye[2] - center[2];
      let len = Math.hypot(zx, zy, zz) || 1;
      zx /= len; zy /= len; zz /= len;

      let xx = up[1] * zz - up[2] * zy;
      let xy = up[2] * zx - up[0] * zz;
      let xz = up[0] * zy - up[1] * zx;
      len = Math.hypot(xx, xy, xz) || 1;
      xx /= len; xy /= len; xz /= len;

      const yx = zy * xz - zz * xy;
      const yy = zz * xx - zx * xz;
      const yz = zx * xy - zy * xx;

      out[0] = xx; out[1] = yx; out[2] = zx; out[3] = 0;
      out[4] = xy; out[5] = yy; out[6] = zy; out[7] = 0;
      out[8] = xz; out[9] = yz; out[10] = zz; out[11] = 0;
      out[12] = -(xx * eye[0] + xy * eye[1] + xz * eye[2]);
      out[13] = -(yx * eye[0] + yy * eye[1] + yz * eye[2]);
      out[14] = -(zx * eye[0] + zy * eye[1] + zz * eye[2]);
      out[15] = 1;
      return out;
    },
    multiply: (out, a, b) => {
      for (let col = 0; col < 4; col++) {
        const c = col * 4;
        const b0 = b[c], b1 = b[c + 1], b2 = b[c + 2], b3 = b[c + 3];
        out[c]     = a[0] * b0 + a[4] * b1 + a[8]  * b2 + a[12] * b3;
        out[c + 1] = a[1] * b0 + a[5] * b1 + a[9]  * b2 + a[13] * b3;
        out[c + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
        out[c + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
      }
      return out;
    },
    fromTRS: (out, t, r, s) => {
      mat4.identity(out);
      const cx = Math.cos(r[0]), sx = Math.sin(r[0]);
      const cy = Math.cos(r[1]), sy = Math.sin(r[1]);
      const cz = Math.cos(r[2]), sz = Math.sin(r[2]);
      const r00 = cy * cz + sy * sx * sz;
      const r01 = cz * sy * sx - cy * sz;
      const r02 = cx * sy;
      const r10 = cx * sz;
      const r11 = cx * cz;
      const r12 = -sx;
      const r20 = -sy * cz + cy * sx * sz;
      const r21 = sy * sz + cy * sx * cz;
      const r22 = cy * cx;

      out[0] = r00 * s[0]; out[1] = r10 * s[0]; out[2]  = r20 * s[0];
      out[4] = r01 * s[1]; out[5] = r11 * s[1]; out[6]  = r21 * s[1];
      out[8] = r02 * s[2]; out[9] = r12 * s[2]; out[10] = r22 * s[2];
      out[12] = t[0]; out[13] = t[1]; out[14] = t[2];
      return out;
    },
    invert: (out, a) => {
      const a00 = a[0], a01 = a[1], a02 = a[2], a03 = a[3];
      const a10 = a[4], a11 = a[5], a12 = a[6], a13 = a[7];
      const a20 = a[8], a21 = a[9], a22 = a[10], a23 = a[11];
      const a30 = a[12], a31 = a[13], a32 = a[14], a33 = a[15];

      const b00 = a00 * a11 - a01 * a10;
      const b01 = a00 * a12 - a02 * a10;
      const b02 = a00 * a13 - a03 * a10;
      const b03 = a01 * a12 - a02 * a11;
      const b04 = a01 * a13 - a03 * a11;
      const b05 = a02 * a13 - a03 * a12;
      const b06 = a20 * a31 - a21 * a30;
      const b07 = a20 * a32 - a22 * a30;
      const b08 = a20 * a33 - a23 * a30;
      const b09 = a21 * a32 - a22 * a31;
      const b10 = a21 * a33 - a23 * a31;
      const b11 = a22 * a33 - a23 * a32;

      let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
      if (Math.abs(det) < 1e-8) return null;
      det = 1.0 / det;

      out[0] = (a11 * b11 - a12 * b10 + a13 * b09) * det;
      out[1] = (a02 * b10 - a01 * b11 - a03 * b09) * det;
      out[2] = (a31 * b05 - a32 * b04 + a33 * b03) * det;
      out[3] = (a22 * b04 - a21 * b05 - a23 * b03) * det;
      out[4] = (a12 * b08 - a10 * b11 - a13 * b07) * det;
      out[5] = (a00 * b11 - a02 * b08 + a03 * b07) * det;
      out[6] = (a32 * b02 - a30 * b05 - a33 * b01) * det;
      out[7] = (a20 * b05 - a22 * b02 + a23 * b01) * det;
      out[8] = (a10 * b10 - a11 * b08 + a13 * b06) * det;
      out[9] = (a01 * b08 - a00 * b10 - a03 * b06) * det;
      out[10] = (a30 * b04 - a31 * b02 + a33 * b00) * det;
      out[11] = (a21 * b02 - a20 * b04 - a23 * b00) * det;
      out[12] = (a11 * b07 - a10 * b09 - a12 * b06) * det;
      out[13] = (a00 * b09 - a01 * b07 + a02 * b06) * det;
      out[14] = (a31 * b01 - a30 * b03 - a32 * b00) * det;
      out[15] = (a20 * b03 - a21 * b01 + a22 * b00) * det;
      return out;
    },
  };

  function norm3(v) {
    const l = Math.hypot(v[0], v[1], v[2]) || 1;
    return [v[0] / l, v[1] / l, v[2] / l];
  }

  function unprojectPoint(ndcX, ndcY, ndcZ, invVP) {
    const x = invVP[0] * ndcX + invVP[4] * ndcY + invVP[8] * ndcZ + invVP[12];
    const y = invVP[1] * ndcX + invVP[5] * ndcY + invVP[9] * ndcZ + invVP[13];
    const z = invVP[2] * ndcX + invVP[6] * ndcY + invVP[10] * ndcZ + invVP[14];
    const w = invVP[3] * ndcX + invVP[7] * ndcY + invVP[11] * ndcZ + invVP[15];
    if (Math.abs(w) < 1e-6) return null;
    return [x / w, y / w, z / w];
  }

  function rayFromUV(u, v, invVP) {
    const ndcX = u * 2.0 - 1.0;
    const ndcY = (1.0 - v) * 2.0 - 1.0;
    const pNear = unprojectPoint(ndcX, ndcY, -1.0, invVP);
    const pFar = unprojectPoint(ndcX, ndcY, 1.0, invVP);
    if (!pNear || !pFar) return null;
    return {
      ro: pNear,
      rd: norm3([pFar[0] - pNear[0], pFar[1] - pNear[1], pFar[2] - pNear[2]]),
    };
  }

  function rayIntersectsAabb(ro, rd, minB, maxB) {
    let tmin = 0.001;
    let tmax = 1e6;
    for (let i = 0; i < 3; i++) {
      const invD = Math.abs(rd[i]) > 1e-7 ? (1.0 / rd[i]) : 1e7;
      let t0 = (minB[i] - ro[i]) * invD;
      let t1 = (maxB[i] - ro[i]) * invD;
      if (t0 > t1) {
        const tmp = t0;
        t0 = t1;
        t1 = tmp;
      }
      tmin = Math.max(tmin, t0);
      tmax = Math.min(tmax, t1);
      if (tmax < tmin) return -1;
    }
    return tmin;
  }

  function resolveEffectiveMood(moodParam) {
    if (moodParam !== 'auto') return moodParam || 'golden_hour';
    const d = new Date();
    const hour = d.getHours() + d.getMinutes() / 60;
    if (hour >= 6.5 && hour < 16.5) return 'day';
    if (hour >= 16.5 && hour < 19.5) return 'golden_hour';
    return 'midnight_neon';
  }

  // ── WebGL2 Shaders ────────────────────────────────────────────────────────
  function compileShader(type, src) {
    const s = gl.createShader(type);
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) {
      console.error(gl.getShaderInfoLog(s));
      gl.deleteShader(s);
      return null;
    }
    return s;
  }

  function createProgram(vsSrc, fsSrc) {
    const p = gl.createProgram();
    const vs = compileShader(gl.VERTEX_SHADER, vsSrc);
    const fs = compileShader(gl.FRAGMENT_SHADER, fsSrc);
    gl.attachShader(p, vs);
    gl.attachShader(p, fs);
    gl.linkProgram(p);
    if (!gl.getProgramParameter(p, gl.LINK_STATUS)) {
      console.error(gl.getProgramInfoLog(p));
    }
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return p;
  }

  const ROOM_VS = `#version 300 es
  precision highp float;
  layout(location = 0) in vec3 a_pos;
  layout(location = 1) in vec3 a_norm;
  layout(location = 2) in vec2 a_uv;

  uniform mat4 u_vp;
  uniform mat4 u_model;

  out vec3 v_world;
  out vec3 v_norm;
  out vec2 v_uv;

  void main() {
    vec4 wp = u_model * vec4(a_pos, 1.0);
    v_world = wp.xyz;
    v_norm = normalize(mat3(u_model) * a_norm);
    v_uv = a_uv;
    gl_Position = u_vp * wp;
  }`;

  const ROOM_FS = `#version 300 es
  precision highp float;

  in vec3 v_world;
  in vec3 v_norm;
  in vec2 v_uv;

  uniform sampler2D u_tex;
  uniform float u_has_tex;
  uniform float u_unlit;
  uniform vec3 u_color;
  uniform vec3 u_emissive;
  uniform float u_roughness;
  uniform float u_uv_scale;
  uniform float u_rim_highlight;
  uniform vec3 u_rim_color;

  uniform vec3 u_cam_pos;
  uniform vec3 u_ambient_sky;
  uniform vec3 u_ambient_floor;

  // Light 1: Exterior Sun / Rain Sky / Night Moon (with direction, range, & curtain gating)
  uniform vec3 u_ext_pos;
  uniform vec3 u_ext_dir;
  uniform vec3 u_ext_color;
  uniform float u_ext_intensity;
  uniform float u_ext_range;
  uniform float u_curtain_open;

  // Light 2: Articulated Brass Desk Lamp (own position, spot cone, & range)
  uniform vec3 u_lamp_pos;
  uniform vec3 u_lamp_dir;
  uniform vec3 u_lamp_color;
  uniform float u_lamp_on;
  uniform float u_lamp_range;

  // Light 3: Under-Shelf / Back-Desk Accent LED Strip (own position, forward-down direction, & range)
  uniform vec3 u_led_pos;
  uniform vec3 u_led_dir;
  uniform vec3 u_led_color;
  uniform float u_led_on;
  uniform float u_led_range;

  // Light 4: Desk Monitor Screen Light (own position, forward cone, & range)
  uniform vec3 u_mon_pos;
  uniform vec3 u_mon_dir;
  uniform vec3 u_mon_color;
  uniform float u_mon_on;
  uniform float u_mon_range;

  out vec4 outColor;

  float range_atten(float d, float maxR) {
    float r = clamp(1.0 - (d / max(maxR, 0.1)), 0.0, 1.0);
    return (r * r) / (1.0 + 0.32 * d * d);
  }

  float soft_ellipse_shadow(vec2 p, vec2 center, vec2 radii, float strength) {
    vec2 q = (p - center) / radii;
    float d2 = dot(q, q);
    return mix(1.0 - strength, 1.0, smoothstep(0.15, 1.45, d2));
  }

  float compute_contact_ao(vec3 wp, vec3 n) {
    float ao = 1.0;
    // Deep architectural wall-floor & corner ambient occlusion
    float wallX = abs(wp.x + 3.45);
    float wallZ = abs(wp.z + 3.45);
    float wallRight = abs(wp.x - 4.25);
    float minWall = min(min(wallX, wallZ), wallRight);
    float cornerAO = smoothstep(0.0, 0.72, minWall + wp.y * 0.30);
    float floorCrevice = smoothstep(0.0, 0.42, wp.y);
    float ceilCrevice = smoothstep(4.2, 3.65, wp.y);
    ao *= mix(0.46, 1.0, cornerAO * (0.58 + 0.42 * floorCrevice) * ceilCrevice);

    // Grounded contact shadows on floor/rug (strictly horizontal surfaces to avoid baseboard artifacts)
    if (wp.y < 0.036 && n.y > 0.80) {
      float underDesk = soft_ellipse_shadow(wp.xz, vec2(-0.55, -2.55), vec2(1.42, 0.66), 0.72);
      float underChair = soft_ellipse_shadow(wp.xz, vec2(-0.14, -1.28), vec2(0.44, 0.44), 0.58);
      float underPotL = soft_ellipse_shadow(wp.xz, vec2(-2.72, -2.55), vec2(0.36, 0.36), 0.65);
      float underPotR = soft_ellipse_shadow(wp.xz, vec2(2.72, -2.32), vec2(0.34, 0.34), 0.62);
      float underBookcase = soft_ellipse_shadow(wp.xz, vec2(1.62, -3.02), vec2(0.62, 0.40), 0.74);
      ao *= underDesk * underChair * underPotL * underPotR * underBookcase;
    }

    // Contact shadows resting on the desk surface
    if (wp.y > 0.93 && wp.y < 1.05 && n.y > 0.35) {
      ao *= soft_ellipse_shadow(wp.xz, vec2(-0.28, -2.79), vec2(0.26, 0.17), 0.56); // monitor base
      ao *= soft_ellipse_shadow(wp.xz, vec2(-1.06, -2.74), vec2(0.18, 0.18), 0.62); // left speaker
      ao *= soft_ellipse_shadow(wp.xz, vec2(0.50, -2.74), vec2(0.18, 0.18), 0.62);  // right speaker
      ao *= soft_ellipse_shadow(wp.xz, vec2(-1.55, -2.42), vec2(0.16, 0.16), 0.54); // lamp base
      ao *= soft_ellipse_shadow(wp.xz, vec2(-0.94, -2.18), vec2(0.10, 0.10), 0.52); // mug coaster
      ao *= soft_ellipse_shadow(wp.xz, vec2(-0.36, -2.28), vec2(0.32, 0.14), 0.35); // keyboard
      ao *= soft_ellipse_shadow(wp.xz, vec2(-1.18, -2.22), vec2(0.18, 0.22), 0.32); // notebook
    }

    // Soft drop shadows directly below floating shelves on the back slat wall
    if (wp.z < -3.15 && wp.x > -1.6 && wp.x < 0.35) {
      float underS1 = 1.0 - 0.38 * smoothstep(-0.24, 0.0, wp.y - 1.86) * (1.0 - smoothstep(0.0, 0.04, wp.y - 1.86));
      float underS2 = 1.0 - 0.34 * smoothstep(-0.24, 0.0, wp.y - 2.36) * (1.0 - smoothstep(0.0, 0.04, wp.y - 2.36));
      ao *= underS1 * underS2;
    }

    return ao;
  }

  float spec_lobe(vec3 N, vec3 L, vec3 V, float rough) {
    vec3 H = normalize(L + V);
    float ndh = max(dot(N, H), 0.0);
    float ndv = max(dot(N, V), 0.0);
    float fresnel = 0.04 + 0.96 * pow(1.0 - ndv, 5.0);
    float shininess = mix(96.0, 8.0, clamp(rough, 0.05, 0.98));
    float normFactor = mix(0.65, 0.08, clamp(rough, 0.05, 0.98));
    return pow(ndh, shininess) * normFactor * (0.45 + 1.85 * fresnel);
  }

  void main() {
    vec3 N = normalize(v_norm);
    vec3 V = normalize(u_cam_pos - v_world);

    vec3 baseCol = u_color;
    if (u_has_tex > 0.5) {
      vec3 tx = texture(u_tex, v_uv * u_uv_scale).rgb;
      baseCol *= tx;
    }

    // Crisp unlit exterior backdrop or self-illuminated monitor display (kept sRGB crisp)
    if (u_unlit > 0.5) {
      vec3 c = baseCol + u_emissive;
      float screenRefl = pow(1.0 - max(dot(N, V), 0.0), 3.0) * 0.05 * u_ext_intensity;
      c += u_ext_color * screenRefl;
      if (u_rim_highlight > 0.01) {
        float fresnel = pow(1.0 - max(dot(N, V), 0.0), 2.1);
        c += u_rim_color * fresnel * u_rim_highlight;
      }
      outColor = vec4(clamp(c, 0.0, 1.0), 1.0);
      return;
    }

    // Convert sRGB material color -> true Linear space for physically plausible lighting
    vec3 albedo = pow(clamp(baseCol, 0.001, 1.0), vec3(2.2));
    vec3 emLin = pow(clamp(u_emissive, 0.0, 1.0), vec3(2.2)) * 2.2;

    float ao = compute_contact_ao(v_world, N);
    float hemi = N.y * 0.5 + 0.5;
    vec3 ambSkyLin = max(u_ambient_sky, vec3(0.0005));
    vec3 ambFloorLin = max(u_ambient_floor, vec3(0.0005));
    vec3 ambient = mix(ambFloorLin, ambSkyLin, hemi) * albedo * ao * 1.15;

    // 1. Exterior Sun / Moon Light with own direction, range, windowpane bars & curtain gap leak
    vec3 extContrib = vec3(0.0);
    if (u_ext_intensity > 0.002) {
      vec3 Lext = normalize(-u_ext_dir);
      float ndlExt = max(dot(N, Lext), 0.0);
      float distExt = length(v_world - u_ext_pos);
      float attenExt = range_atten(distExt, u_ext_range);

      float winGate = 1.0;
      if (v_world.x > -3.20 && v_world.y < 3.1 && v_world.z > -3.35) {
        float tProj = (v_world.x - (-3.32)) / max(-u_ext_dir.x, 0.15);
        vec3 hitAtWin = v_world + u_ext_dir * tProj;
        float inZ = smoothstep(-2.42, -2.26, hitAtWin.z) * (1.0 - smoothstep(0.66, 0.82, hitAtWin.z));
        float inY = smoothstep(0.65, 0.78, hitAtWin.y) * (1.0 - smoothstep(2.90, 3.04, hitAtWin.y));
        float barY = smoothstep(0.018, 0.065, abs(fract((hitAtWin.y - 0.70) / 0.76) - 0.5) * 0.76);
        float barZ = smoothstep(0.018, 0.065, abs(fract((hitAtWin.z + 2.35) / 1.04) - 0.5) * 1.04);
        float slitMask = exp(-pow((hitAtWin.z + 0.80) / 0.16, 2.0));
        float curtainPass = mix(0.03 + 0.16 * slitMask, 1.0, u_curtain_open);
        winGate = mix(0.02, 1.0, inZ * inY * min(barY, barZ) * curtainPass);
      }
      float specExt = spec_lobe(N, Lext, V, u_roughness) * 0.55;
      vec3 extLinCol = pow(clamp(u_ext_color, 0.001, 1.0), vec3(1.8));
      extContrib = (albedo * ndlExt + extLinCol * specExt) * extLinCol * (u_ext_intensity * 1.45) * attenExt * winGate * mix(0.55, 1.0, ao);
    }

    // 2. Desk Lamp Directional Spotlight + Range Falloff
    vec3 lampContrib = vec3(0.0);
    if (u_lamp_on > 0.002) {
      vec3 toSurf = v_world - u_lamp_pos;
      float dLamp = length(toSurf);
      vec3 dirToSurf = toSurf / max(dLamp, 0.001);
      vec3 Llamp = -dirToSurf;
      float spot = smoothstep(0.12, 0.76, dot(dirToSurf, normalize(u_lamp_dir)));
      float attenLamp = range_atten(dLamp, u_lamp_range);
      float ndlLamp = max(dot(N, Llamp), 0.0);
      float specLamp = spec_lobe(N, Llamp, V, u_roughness) * 0.65;
      vec3 lampLinCol = pow(clamp(u_lamp_color, 0.001, 1.0), vec3(1.8));
      lampContrib = (albedo * ndlLamp + lampLinCol * specLamp) * lampLinCol * attenLamp * spot * 5.2 * u_lamp_on;
    }

    // 3. Under-Shelf Accent LED Directional Wash + Range Falloff
    vec3 ledContrib = vec3(0.0);
    if (u_led_on > 0.002) {
      vec3 toSurf = v_world - u_led_pos;
      float dLed = length(toSurf);
      vec3 dirToSurf = toSurf / max(dLed, 0.001);
      float coneLed = smoothstep(-0.25, 0.55, dot(dirToSurf, normalize(u_led_dir)));
      float attenLed = range_atten(dLed, u_led_range);
      float ndlLed = max(dot(N, -dirToSurf), 0.0);
      vec3 ledLinCol = pow(clamp(u_led_color, 0.001, 1.0), vec3(1.8));
      float specLed = spec_lobe(N, -dirToSurf, V, u_roughness) * 0.28;
      ledContrib = (albedo * (0.25 + 0.75 * ndlLed) + ledLinCol * specLed) * ledLinCol * attenLed * coneLed * 2.4 * u_led_on;
    }

    // 4. Desk Monitor Screen Forward Glow + Range Falloff
    vec3 monContrib = vec3(0.0);
    if (u_mon_on > 0.002) {
      vec3 toSurf = v_world - u_mon_pos;
      float dMon = length(toSurf);
      vec3 dirToSurf = toSurf / max(dMon, 0.001);
      float coneMon = smoothstep(0.05, 0.72, dot(dirToSurf, normalize(u_mon_dir)));
      float attenMon = range_atten(dMon, u_mon_range);
      float ndlMon = max(dot(N, -dirToSurf), 0.0);
      vec3 monLinCol = pow(clamp(u_mon_color, 0.001, 1.0), vec3(1.8));
      float specMon = spec_lobe(N, -dirToSurf, V, u_roughness) * 0.25;
      monContrib = (albedo * (0.18 + 0.82 * ndlMon) + monLinCol * specMon) * monLinCol * attenMon * coneMon * 1.65 * u_mon_on;
    }

    // Subtle glossy rim sheen on smooth wood/metal facing interior room
    float grazing = pow(1.0 - max(dot(N, V), 0.0), 4.0) * (1.0 - clamp(u_roughness, 0.1, 0.95));
    vec3 envReflect = ambSkyLin * grazing * 0.22;

    vec3 lit = ambient + extContrib + lampContrib + ledContrib + monContrib + envReflect + emLin;

    if (u_rim_highlight > 0.01) {
      float fresnel = pow(1.0 - max(dot(N, V), 0.0), 2.1);
      lit += u_rim_color * fresnel * u_rim_highlight;
    }

    // ACES Filmic Tone Mapping + Linear->sRGB Gamma
    lit = (lit * (2.51 * lit + 0.03)) / (lit * (2.43 * lit + 0.59) + 0.14);
    lit = pow(clamp(lit, 0.0, 1.0), vec3(1.0 / 2.2));
    outColor = vec4(lit, 1.0);
  }`;

  const GLASS_FS = `#version 300 es
  precision highp float;
  in vec2 v_uv;
  uniform vec3 u_color;
  uniform float u_alpha;
  out vec4 outColor;
  void main() {
    // Subtle windowpane interior reflection sheen (stronger near corners/vertical edges)
    float edge = pow(abs(v_uv.x - 0.5) * 2.0, 1.8) * 0.55 + (1.0 - v_uv.y) * 0.22;
    float glint = smoothstep(0.65, 0.98, 1.0 - abs(v_uv.x * 0.85 - v_uv.y * 0.65 - 0.18)) * 0.28;
    float a = clamp(u_alpha * (0.35 + edge + glint), 0.0, 0.22);
    outColor = vec4(u_color, a);
  }`;

  const BEAM_VS = `#version 300 es
  precision highp float;
  layout(location = 0) in vec3 a_pos;
  layout(location = 1) in vec3 a_norm;
  layout(location = 2) in vec2 a_uv;
  uniform mat4 u_vp;
  uniform mat4 u_model;
  out vec2 v_uv;
  void main() {
    v_uv = a_uv;
    gl_Position = u_vp * u_model * vec4(a_pos, 1.0);
  }`;

  const BEAM_FS = `#version 300 es
  precision highp float;
  in vec2 v_uv;
  uniform vec3 u_color;
  uniform float u_alpha;
  out vec4 outColor;
  void main() {
    float edgeFade = sin(clamp(v_uv.x, 0.0, 1.0) * 3.14159);
    float lengthFade = (1.0 - smoothstep(0.08, 1.0, v_uv.y)) * smoothstep(0.0, 0.14, v_uv.y);
    float a = edgeFade * edgeFade * lengthFade * u_alpha;
    outColor = vec4(u_color * a, a);
  }`;

  const PARTICLE_VS = `#version 300 es
  precision highp float;
  layout(location = 0) in vec3 a_pos;
  layout(location = 1) in float a_size;
  layout(location = 2) in float a_alpha;
  uniform mat4 u_vp;
  uniform float u_dpi;
  out float v_alpha;
  void main() {
    v_alpha = a_alpha;
    gl_Position = u_vp * vec4(a_pos, 1.0);
    gl_PointSize = clamp(a_size * u_dpi / max(gl_Position.w, 0.1), 1.5, 42.0);
  }`;

  const PARTICLE_FS = `#version 300 es
  precision highp float;
  in float v_alpha;
  uniform vec3 u_color;
  out vec4 outColor;
  void main() {
    vec2 d = gl_PointCoord - vec2(0.5);
    float r2 = dot(d, d) * 4.0;
    if (r2 > 1.0) discard;
    float soft = exp(-r2 * 2.8) * (1.0 - r2);
    float a = soft * v_alpha;
    outColor = vec4(u_color * a, a);
  }`;

  const roomProg = createProgram(ROOM_VS, ROOM_FS);
  const beamProg = createProgram(BEAM_VS, BEAM_FS);
  const glassProg = createProgram(BEAM_VS, GLASS_FS);
  const particleProg = createProgram(PARTICLE_VS, PARTICLE_FS);

  const roomLoc = {};
  for (const name of [
    'u_vp', 'u_model', 'u_tex', 'u_has_tex', 'u_unlit', 'u_color', 'u_emissive',
    'u_roughness', 'u_uv_scale', 'u_rim_highlight', 'u_rim_color', 'u_cam_pos',
    'u_ambient_sky', 'u_ambient_floor',
    'u_ext_pos', 'u_ext_dir', 'u_ext_color', 'u_ext_intensity', 'u_ext_range', 'u_curtain_open',
    'u_lamp_pos', 'u_lamp_dir', 'u_lamp_color', 'u_lamp_on', 'u_lamp_range',
    'u_led_pos', 'u_led_dir', 'u_led_color', 'u_led_on', 'u_led_range',
    'u_mon_pos', 'u_mon_dir', 'u_mon_color', 'u_mon_on', 'u_mon_range',
  ]) {
    roomLoc[name] = gl.getUniformLocation(roomProg, name);
  }

  // ── Geometry Builders ─────────────────────────────────────────────────────
  function createMesh(positions, normals, uvs, indices) {
    const vao = gl.createVertexArray();
    gl.bindVertexArray(vao);
    const vbo = gl.createBuffer();
    const count = positions.length / 3;
    const data = new Float32Array(count * 8);
    for (let i = 0; i < count; i++) {
      data[i * 8 + 0] = positions[i * 3 + 0];
      data[i * 8 + 1] = positions[i * 3 + 1];
      data[i * 8 + 2] = positions[i * 3 + 2];
      data[i * 8 + 3] = normals[i * 3 + 0];
      data[i * 8 + 4] = normals[i * 3 + 1];
      data[i * 8 + 5] = normals[i * 3 + 2];
      data[i * 8 + 6] = uvs[i * 2 + 0];
      data[i * 8 + 7] = uvs[i * 2 + 1];
    }
    gl.bindBuffer(gl.ARRAY_BUFFER, vbo);
    gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
    gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 32, 0);
    gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 3, gl.FLOAT, false, 32, 12);
    gl.enableVertexAttribArray(2); gl.vertexAttribPointer(2, 2, gl.FLOAT, false, 32, 24);
    const ibo = gl.createBuffer();
    gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, ibo);
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint16Array(indices), gl.STATIC_DRAW);
    gl.bindVertexArray(null);
    return { vao, count: indices.length };
  }

  function makeBoxMesh() {
    const p = [
      -0.5,-0.5, 0.5,  0.5,-0.5, 0.5,  0.5, 0.5, 0.5, -0.5, 0.5, 0.5,
       0.5,-0.5,-0.5, -0.5,-0.5,-0.5, -0.5, 0.5,-0.5,  0.5, 0.5,-0.5,
      -0.5, 0.5, 0.5,  0.5, 0.5, 0.5,  0.5, 0.5,-0.5, -0.5, 0.5,-0.5,
      -0.5,-0.5,-0.5,  0.5,-0.5,-0.5,  0.5,-0.5, 0.5, -0.5,-0.5, 0.5,
       0.5,-0.5, 0.5,  0.5,-0.5,-0.5,  0.5, 0.5,-0.5,  0.5, 0.5, 0.5,
      -0.5,-0.5,-0.5, -0.5,-0.5, 0.5, -0.5, 0.5, 0.5, -0.5, 0.5,-0.5,
    ];
    const n = [
      0,0,1, 0,0,1, 0,0,1, 0,0,1,
      0,0,-1, 0,0,-1, 0,0,-1, 0,0,-1,
      0,1,0, 0,1,0, 0,1,0, 0,1,0,
      0,-1,0, 0,-1,0, 0,-1,0, 0,-1,0,
      1,0,0, 1,0,0, 1,0,0, 1,0,0,
      -1,0,0, -1,0,0, -1,0,0, -1,0,0,
    ];
    const uv = [], idx = [];
    for (let f = 0; f < 6; f++) {
      uv.push(0, 1, 1, 1, 1, 0, 0, 0);
      const o = f * 4;
      idx.push(o, o + 1, o + 2, o, o + 2, o + 3);
    }
    return createMesh(p, n, uv, idx);
  }

  function makePlaneMesh() {
    return createMesh(
      [-0.5, -0.5, 0,  0.5, -0.5, 0,  0.5, 0.5, 0, -0.5, 0.5, 0],
      [0, 0, 1,  0, 0, 1,  0, 0, 1,  0, 0, 1],
      [0, 1,  1, 1,  1, 0,  0, 0],
      [0, 1, 2,  0, 2, 3]
    );
  }

  function makeFrustumMesh(topScale = 1.0, segs = 18) {
    const p = [], n = [], uv = [], idx = [];
    for (let i = 0; i <= segs; i++) {
      const a = (i / segs) * Math.PI * 2;
      const ca = Math.cos(a), sa = Math.sin(a);
      p.push(ca * 0.5, -0.5, sa * 0.5, ca * 0.5 * topScale, 0.5, sa * 0.5 * topScale);
      n.push(ca, 0.25, sa, ca, 0.25, sa);
      uv.push(i / segs, 1, i / segs, 0);
    }
    for (let i = 0; i < segs; i++) {
      const o = i * 2;
      idx.push(o, o + 2, o + 3, o, o + 3, o + 1);
    }
    const tc = p.length / 3;
    p.push(0, 0.5, 0); n.push(0, 1, 0); uv.push(0.5, 0.5);
    for (let i = 0; i <= segs; i++) {
      const a = (i / segs) * Math.PI * 2;
      p.push(Math.cos(a) * 0.5 * topScale, 0.5, Math.sin(a) * 0.5 * topScale);
      n.push(0, 1, 0);
      uv.push(0.5 + Math.cos(a) * 0.5, 0.5 + Math.sin(a) * 0.5);
      if (i < segs) idx.push(tc, tc + 1 + i, tc + 2 + i);
    }
    return createMesh(p, n, uv, idx);
  }

  function makeLeafMesh() {
    const p = [], n = [], uv = [], idx = [];
    const segs = 10;
    const cols = 4;
    for (let i = 0; i <= segs; i++) {
      const t = i / segs;
      // Organic cordate / tropical monstera leaf profile: narrow petiole collar -> lush round belly -> pointed tip
      const contour = t < 0.12
        ? 0.04 + (t / 0.12) * 0.20
        : Math.sin(Math.pow((t - 0.05) / 0.95, 0.72) * Math.PI) * 0.33 * (1.0 - 0.18 * t);
      const y = t * 1.05;
      const arch = Math.pow(t, 1.85) * 0.44;
      for (let j = 0; j <= cols; j++) {
        const s = (j / cols) * 2.0 - 1.0; // -1 .. +1 across width
        const x = s * contour;
        const cup = (1.0 - Math.abs(s)) * -0.025 + Math.abs(s) * 0.032;
        const vy = y - arch * 0.75;
        const vz = arch + cup;
        const nx = s * 0.38;
        const ny = 0.72 + t * 0.15;
        const nz = -0.36;
        const nl = Math.hypot(nx, ny, nz) || 1;
        p.push(x, vy, vz);
        n.push(nx / nl, ny / nl, nz / nl);
        uv.push(j / cols, 1.0 - t);
      }
    }
    const stride = cols + 1;
    for (let i = 0; i < segs; i++) {
      for (let j = 0; j < cols; j++) {
        const a = i * stride + j;
        const b = a + 1;
        const c = a + stride;
        const d = c + 1;
        idx.push(a, d, b, a, c, d);
      }
    }
    return createMesh(p, n, uv, idx);
  }

  function makeBladeLeafMesh() {
    const p = [], n = [], uv = [], idx = [];
    const segs = 9;
    const cols = 2;
    for (let i = 0; i <= segs; i++) {
      const t = i / segs;
      const w = (0.045 + Math.sin(Math.pow(t, 0.65) * Math.PI) * 0.085) * (1.0 - 0.45 * Math.pow(t, 3.0));
      const y = t * 1.0;
      const bend = Math.pow(t, 2.0) * 0.14;
      const twist = Math.sin(t * 2.5) * 0.025;
      for (let j = 0; j <= cols; j++) {
        const s = j - 1; // -1, 0, +1
        const x = s * w;
        const z = bend + Math.abs(s) * 0.015 + s * twist;
        p.push(x, y, z);
        const nl = Math.hypot(s * 0.32, 0.3, -1.0) || 1;
        n.push((s * 0.32) / nl, 0.3 / nl, -1.0 / nl);
        uv.push(j / cols, 1.0 - t);
      }
    }
    for (let i = 0; i < segs; i++) {
      const r0 = i * 3, r1 = (i + 1) * 3;
      idx.push(r0, r1 + 1, r0 + 1, r0, r1, r1 + 1);
      idx.push(r0 + 1, r1 + 2, r0 + 2, r0 + 1, r1 + 1, r1 + 2);
    }
    return createMesh(p, n, uv, idx);
  }

  function makePleatedCurtainMesh(folds = 14) {
    const cols = folds * 2;
    const p = [], n = [], uv = [], idx = [];
    for (let j = 0; j <= 1; j++) {
      const y = j === 0 ? -0.5 : 0.5;
      for (let i = 0; i <= cols; i++) {
        const u = i / cols;
        const x = u - 0.5;
        const wave = Math.sin(u * folds * Math.PI * 2) * (j === 0 ? 0.065 : 0.036);
        p.push(x, y, wave);
        const nx = -Math.cos(u * folds * Math.PI * 2) * 0.52;
        const nz = 1.0;
        const l = Math.hypot(nx, nz);
        n.push(nx / l, 0, nz / l);
        uv.push(u, 1 - j);
      }
    }
    const row = cols + 1;
    for (let i = 0; i < cols; i++) {
      idx.push(i, i + 1, row + i + 1, i, row + i + 1, row + i);
    }
    return createMesh(p, n, uv, idx);
  }

  function makeRoundedBoxMesh(radius = 0.16, segs = 5) {
    const r = Math.min(0.45, Math.max(0.02, radius));
    const core = 0.5 - r;
    const p = [], n = [], uv = [], idx = [];
    const faces = [
      (u, v) => [ u,  v,  0.5], // +Z
      (u, v) => [-u,  v, -0.5], // -Z
      (u, v) => [ u,  0.5, -v], // +Y
      (u, v) => [ u, -0.5,  v], // -Y
      (u, v) => [ 0.5,  v, -u], // +X
      (u, v) => [-0.5,  v,  u], // -X
    ];
    for (let f = 0; f < 6; f++) {
      const base = p.length / 3;
      for (let j = 0; j <= segs; j++) {
        const tv = j / segs;
        const v = (tv - 0.5);
        for (let i = 0; i <= segs; i++) {
          const tu = i / segs;
          const u = (tu - 0.5);
          const raw = faces[f](u, v);
          const cx = Math.max(-core, Math.min(core, raw[0]));
          const cy = Math.max(-core, Math.min(core, raw[1]));
          const cz = Math.max(-core, Math.min(core, raw[2]));
          let dx = raw[0] - cx, dy = raw[1] - cy, dz = raw[2] - cz;
          const len = Math.hypot(dx, dy, dz);
          if (len > 1e-5) {
            dx /= len; dy /= len; dz /= len;
            p.push(cx + dx * r, cy + dy * r, cz + dz * r);
            n.push(dx, dy, dz);
          } else {
            const fn = [
              [0, 0, 1], [0, 0, -1], [0, 1, 0], [0, -1, 0], [1, 0, 0], [-1, 0, 0]
            ][f];
            p.push(raw[0], raw[1], raw[2]);
            n.push(fn[0], fn[1], fn[2]);
          }
          uv.push(tu, 1 - tv);
        }
      }
      const stride = segs + 1;
      for (let j = 0; j < segs; j++) {
        for (let i = 0; i < segs; i++) {
          const a = base + j * stride + i;
          const b = a + 1;
          const c = a + stride;
          const d = c + 1;
          idx.push(a, b, d, a, d, c);
        }
      }
    }
    return createMesh(p, n, uv, idx);
  }

  const boxMesh = makeBoxMesh();
  const bevelMesh = makeRoundedBoxMesh(0.055, 3);
  const cushionMesh = makeRoundedBoxMesh(0.18, 5);
  const armPadMesh = makeRoundedBoxMesh(0.24, 4);
  const planeMesh = makePlaneMesh();
  const cylMesh = makeFrustumMesh(1.0, 20);
  const potMesh = makeFrustumMesh(1.22, 18);
  const shadeMesh = makeFrustumMesh(0.45, 20);
  const leafMesh = makeLeafMesh();
  const bladeMesh = makeBladeLeafMesh();
  const curtainMesh = makePleatedCurtainMesh(12);

  // ── Procedural Canvas Textures ────────────────────────────────────────────
  function makeCanvasTexture(width, height, drawFn, repeat = true, mipmaps = true) {
    const c = document.createElement('canvas');
    c.width = width;
    c.height = height;
    const ctx = c.getContext('2d');
    drawFn(ctx, width, height);
    const tex = gl.createTexture();
    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, c);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, mipmaps ? gl.LINEAR_MIPMAP_LINEAR : gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, repeat ? gl.REPEAT : gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, repeat ? gl.REPEAT : gl.CLAMP_TO_EDGE);
    if (mipmaps) gl.generateMipmap(gl.TEXTURE_2D);
    return { tex, canvas: c, ctx };
  }

  const wallTex = makeCanvasTexture(256, 256, (ctx, w, h) => {
    ctx.fillStyle = '#e8e4de';
    ctx.fillRect(0, 0, w, h);
    // Subtle plaster micro-grain & warm organic trowel mottling
    for (let i = 0; i < 420; i++) {
      const rx = ((i * 197 + 13) % w);
      const ry = ((i * 131 + 29) % h);
      const sz = 1 + (i % 3);
      ctx.fillStyle = i % 2 === 0 ? 'rgba(255, 252, 246, 0.06)' : 'rgba(65, 58, 52, 0.055)';
      ctx.fillRect(rx, ry, sz, sz);
    }
    for (let j = 0; j < 18; j++) {
      const cx = (j * 91) % w, cy = (j * 73) % h;
      const g = ctx.createRadialGradient(cx, cy, 4, cx, cy, 44);
      g.addColorStop(0, j % 2 === 0 ? 'rgba(255, 250, 242, 0.045)' : 'rgba(40, 35, 30, 0.04)');
      g.addColorStop(1, 'rgba(232, 228, 222, 0)');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    }
  });

  const woodTex = makeCanvasTexture(512, 512, (ctx, w, h) => {
    ctx.fillStyle = '#683f25';
    ctx.fillRect(0, 0, w, h);
    const planks = 8;
    const ph = h / planks;
    for (let p = 0; p < planks; p++) {
      const shade = 0.80 + ((p * 37) % 10) * 0.036;
      ctx.fillStyle = `rgb(${Math.round(120 * shade)}, ${Math.round(73 * shade)}, ${Math.round(42 * shade)})`;
      ctx.fillRect(0, p * ph + 2, w, ph - 3);
      // Fine multi-layer organic wood grain fibers + subtle darker growth knots
      ctx.lineWidth = 1.1;
      for (let g = 0; g < 18; g++) {
        const y = p * ph + 3 + (g / 18) * (ph - 6);
        ctx.strokeStyle = g % 3 === 0 ? 'rgba(28, 12, 5, 0.30)' : 'rgba(205, 145, 95, 0.08)';
        ctx.beginPath();
        ctx.moveTo(0, y);
        ctx.bezierCurveTo(w * 0.32, y + Math.sin(g * 1.4 + p) * 3.0, w * 0.68, y - Math.cos(g + p) * 2.8, w, y);
        ctx.stroke();
      }
      ctx.fillStyle = 'rgba(14, 6, 2, 0.68)';
      ctx.fillRect(0, p * ph, w, 2.5);
      ctx.fillStyle = 'rgba(235, 185, 130, 0.09)';
      ctx.fillRect(0, p * ph + 2.5, w, 1.2);
      const seamX = ((p * 173 + 61) % (w - 60)) + 30;
      ctx.fillStyle = 'rgba(14, 6, 2, 0.65)';
      ctx.fillRect(seamX, p * ph, 2.0, ph);
    }
  });

  const slatTex = makeCanvasTexture(256, 256, (ctx, w, h) => {
    ctx.fillStyle = '#120b08';
    ctx.fillRect(0, 0, w, h);
    for (let x = 0; x < w; x += 16) {
      const slG = ctx.createLinearGradient(x + 2, 0, x + 13, 0);
      slG.addColorStop(0, '#6a4229');
      slG.addColorStop(0.55, '#583520');
      slG.addColorStop(1, '#392112');
      ctx.fillStyle = slG;
      ctx.fillRect(x + 2, 0, 11, h);
      // Subtle vertical wood grain per slat
      ctx.fillStyle = 'rgba(22, 10, 4, 0.22)';
      ctx.fillRect(x + 5, 0, 1.2, h);
      ctx.fillRect(x + 9, 0, 1.0, h);
    }
  });

  const rugTex = makeCanvasTexture(256, 256, (ctx, w, h) => {
    ctx.fillStyle = '#282e3d';
    ctx.fillRect(0, 0, w, h);
    // Woven wool herringbone / textile weave
    for (let y = 0; y < h; y += 4) {
      for (let x = 0; x < w; x += 4) {
        ctx.fillStyle = ((x + y) % 8 === 0) ? 'rgba(255,255,255,0.045)' : 'rgba(10,12,20,0.08)';
        ctx.fillRect(x, y, 2, 2);
      }
    }
    ctx.strokeStyle = '#47526c';
    ctx.lineWidth = 10;
    ctx.strokeRect(14, 14, w - 28, h - 28);
    ctx.strokeStyle = 'rgba(218, 162, 110, 0.30)';
    ctx.lineWidth = 2.0;
    for (let i = 34; i < w - 34; i += 20) {
      ctx.beginPath(); ctx.moveTo(30, i); ctx.lineTo(w - 30, i); ctx.stroke();
    }
  }, false);

  const fabricTex = makeCanvasTexture(128, 128, (ctx, w, h) => {
    ctx.fillStyle = '#d4cabe';
    ctx.fillRect(0, 0, w, h);
    // Woven boucle / linen upholstery crosshatch weave
    for (let y = 0; y < h; y += 3) {
      ctx.fillStyle = (y % 6 === 0) ? 'rgba(255,250,244,0.10)' : 'rgba(42,34,28,0.11)';
      ctx.fillRect(0, y, w, 1.5);
    }
    for (let x = 0; x < w; x += 3) {
      ctx.fillStyle = (x % 6 === 0) ? 'rgba(255,250,244,0.08)' : 'rgba(42,34,28,0.09)';
      ctx.fillRect(x, 0, 1.5, h);
    }
  });

  const kbTex = makeCanvasTexture(256, 128, (ctx, w, h) => {
    ctx.fillStyle = '#1b1e28';
    ctx.fillRect(0, 0, w, h);
    // 5 rows of mechanical keycaps with dark gaps & terracotta Esc + slate Enter accents
    const rows = 5;
    const cols = 15;
    const kw = (w - 16) / cols;
    const kh = (h - 14) / rows;
    for (let r = 0; r < rows; r++) {
      for (let c = 0; c < cols; c++) {
        if (r === 4 && c >= 4 && c <= 9) {
          if (c > 4) continue;
          ctx.fillStyle = '#485064';
          ctx.fillRect(8 + c * kw + 1, 7 + r * kh + 1, kw * 6 - 3, kh - 3);
          continue;
        }
        const isEsc = r === 0 && c === 0;
        const isEnter = r === 2 && c >= cols - 2;
        const isMod = c === 0 || c === cols - 1 || r === 4;
        ctx.fillStyle = isEsc ? '#c85a42' : isEnter ? '#3d7b92' : isMod ? '#393e4e' : '#b8becd';
        ctx.fillRect(8 + c * kw + 1, 7 + r * kh + 1, kw - 2.5, kh - 2.5);
      }
    }
  }, false);

  const curtainTex = makeCanvasTexture(128, 128, (ctx, w, h) => {
    const grad = ctx.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0, '#cfc2b6');
    grad.addColorStop(0.7, '#d8c9bc');
    grad.addColorStop(1, '#baa494');
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, w, h);
    for (let y = 0; y < h; y += 3) {
      ctx.fillStyle = y % 6 === 0 ? 'rgba(72, 54, 42, 0.05)' : 'rgba(255, 250, 245, 0.04)';
      ctx.fillRect(0, y, w, 1.5);
    }
    ctx.fillStyle = 'rgba(75, 55, 42, 0.11)';
    for (let x = 0; x < w; x += 6) ctx.fillRect(x, 0, 2, h);
  });

  const artTex = makeCanvasTexture(220, 280, (ctx, w, h) => {
    // Cream passe-partout museum mat border
    ctx.fillStyle = '#e7dfd4';
    ctx.fillRect(0, 0, w, h);
    ctx.strokeStyle = 'rgba(42, 32, 24, 0.25)';
    ctx.lineWidth = 2;
    ctx.strokeRect(20, 22, w - 40, h - 44);
    ctx.save();
    ctx.beginPath();
    ctx.rect(21, 23, w - 42, h - 46);
    ctx.clip();
    const g = ctx.createLinearGradient(0, 23, 0, h - 23);
    g.addColorStop(0, '#1e2842');
    g.addColorStop(0.55, '#a85955');
    g.addColorStop(1, '#ecc187');
    ctx.fillStyle = g;
    ctx.fillRect(21, 23, w - 42, h - 46);
    ctx.fillStyle = '#ffe5ad';
    ctx.beginPath(); ctx.arc(w * 0.5, h * 0.44, 24, 0, Math.PI * 2); ctx.fill();
    ctx.fillStyle = '#271e2f';
    ctx.beginPath();
    ctx.moveTo(21, h - 23); ctx.lineTo(21, h * 0.68); ctx.lineTo(w * 0.40, h * 0.54);
    ctx.lineTo(w * 0.66, h * 0.66); ctx.lineTo(w - 21, h * 0.56); ctx.lineTo(w - 21, h - 23);
    ctx.fill();
    ctx.restore();
  }, false);

  const leafTex = makeCanvasTexture(128, 128, (ctx, w, h) => {
    const lg = ctx.createLinearGradient(0, h, 0, 0);
    lg.addColorStop(0, '#2e6634');
    lg.addColorStop(0.55, '#4c8e4b');
    lg.addColorStop(1, '#68ad59');
    ctx.fillStyle = lg;
    ctx.fillRect(0, 0, w, h);

    // Subtle botanical leaf edge shading + central midrib + lateral ribs
    const edgeDark = ctx.createLinearGradient(0, 0, w, 0);
    edgeDark.addColorStop(0, 'rgba(18, 42, 20, 0.34)');
    edgeDark.addColorStop(0.5, 'rgba(255, 255, 255, 0.08)');
    edgeDark.addColorStop(1, 'rgba(18, 42, 20, 0.34)');
    ctx.fillStyle = edgeDark;
    ctx.fillRect(0, 0, w, h);

    ctx.strokeStyle = 'rgba(190, 232, 160, 0.45)';
    ctx.lineWidth = 2.6;
    ctx.beginPath();
    ctx.moveTo(w * 0.5, h);
    ctx.lineTo(w * 0.5, h * 0.08);
    ctx.stroke();

    ctx.strokeStyle = 'rgba(182, 224, 152, 0.25)';
    ctx.lineWidth = 1.4;
    for (let v = 1; v <= 6; v++) {
      const y0 = h * (1.0 - v * 0.13);
      const yTip = y0 - h * 0.14;
      ctx.beginPath();
      ctx.moveTo(w * 0.5, y0);
      ctx.quadraticCurveTo(w * 0.28, y0 - h * 0.04, w * 0.10, yTip);
      ctx.moveTo(w * 0.5, y0);
      ctx.quadraticCurveTo(w * 0.72, y0 - h * 0.04, w * 0.90, yTip);
      ctx.stroke();
    }
  }, false);

  const bladeTex = makeCanvasTexture(64, 128, (ctx, w, h) => {
    const bg = ctx.createLinearGradient(0, h, 0, 0);
    bg.addColorStop(0, '#204a2b');
    bg.addColorStop(0.5, '#3b7a46');
    bg.addColorStop(1, '#5d9e58');
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);
    // Variegated cream-lime vertical edge stripes (Sansevieria / Snake Plant)
    ctx.fillStyle = 'rgba(176, 214, 124, 0.55)';
    ctx.fillRect(0, 0, 6, h);
    ctx.fillRect(w - 6, 0, 6, h);
    ctx.fillStyle = 'rgba(20, 48, 25, 0.28)';
    for (let y = 10; y < h; y += 16) {
      ctx.fillRect(6, y, w - 12, 5);
    }
  }, false);

  const skyTexObj = makeCanvasTexture(1024, 768, () => {}, false, false);
  let lastSkyMood = '';
  let skyTick = 0;
  const cityLayerCache = {};

  const monitorTexObj = makeCanvasTexture(512, 320, () => {}, false, false);
  let monTick = 0;

  function seededRand(n) {
    const x = Math.sin(n * 127.1 + 311.7) * 43758.5453;
    return x - Math.floor(x);
  }

  function buildCityLayer(mood) {
    if (cityLayerCache[mood]) return cityLayerCache[mood];
    const w = 1024, h = 768;
    const c = document.createElement('canvas');
    c.width = w;
    c.height = h;
    const ctx = c.getContext('2d');

    if (mood === 'off') {
      // Very faint silhouette of horizon buildings for near-total darkness
      ctx.fillStyle = '#03050a';
      for (let i = 0; i < 24; i++) {
        const bw = 28 + seededRand(i * 7) * 44;
        const bh = 95 + seededRand(i * 11) * 185;
        const bx = i * 44 - 8;
        ctx.fillRect(bx, h - bh, bw, bh);
      }
      const lit = [[210, 560], [368, 495], [610, 520], [790, 580]];
      for (const [lx, ly] of lit) {
        ctx.fillStyle = 'rgba(255, 200, 120, 0.16)';
        ctx.fillRect(lx, ly, 2, 2);
      }
      cityLayerCache[mood] = c;
      return c;
    }

    const isDay = mood === 'day';
    const isSunset = mood === 'golden_hour';
    const isRain = mood === 'rainy_twilight';
    const waterTop = 556;
    const waterBot = 626;

    // 1. Distant Mountain Ridge behind skyline
    ctx.beginPath();
    ctx.moveTo(0, waterTop);
    for (let mx = 0; mx <= w; mx += 32) {
      const mH = 44 + Math.sin(mx * 0.008) * 32 + Math.cos(mx * 0.019 + 1.2) * 20;
      ctx.lineTo(mx, waterTop - mH);
    }
    ctx.lineTo(w, waterTop);
    ctx.closePath();
    ctx.fillStyle = isDay ? 'rgba(98, 134, 174, 0.42)'
      : isSunset ? 'rgba(72, 42, 62, 0.62)'
        : isRain ? 'rgba(18, 34, 52, 0.68)'
          : 'rgba(14, 22, 48, 0.72)';
    ctx.fill();

    // 2. Horizon City Glow Mist behind far skyscrapers
    const mistG = ctx.createLinearGradient(0, 390, 0, waterTop + 20);
    mistG.addColorStop(0, 'rgba(0,0,0,0)');
    mistG.addColorStop(
      0.7,
      isDay ? 'rgba(205, 232, 255, 0.30)'
        : isSunset ? 'rgba(255, 165, 98, 0.34)'
          : isRain ? 'rgba(60, 110, 148, 0.25)'
            : 'rgba(56, 82, 146, 0.24)'
    );
    mistG.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = mistG;
    ctx.fillRect(0, 390, w, 190);

    // 3. Far Architectural Harbor Skyline (layered above bay water)
    const farCount = 34;
    for (let i = 0; i < farCount; i++) {
      const bx = Math.round((i / farCount) * w - 10 + (seededRand(i * 3) - 0.5) * 14);
      const bw = Math.round(22 + seededRand(i * 5 + 2) * 28);
      const isLandmarkL = i === 11; // IFC-style tall arched skyscraper
      const isLandmarkR = i === 21; // Faceted diagonal truss tower
      const bh = isLandmarkL ? 275 : isLandmarkR ? 245 : Math.round(90 + seededRand(i * 13) * 148);
      const by = waterTop - bh;

      const bodyCol = isDay
        ? (i % 2 === 0 ? '#5c7a9b' : '#4d6a8a')
        : isSunset
          ? (i % 2 === 0 ? '#30243d' : '#261d34')
          : isRain
            ? (i % 2 === 0 ? '#16283e' : '#112032')
            : (i % 2 === 0 ? '#111936' : '#0d142c');

      ctx.fillStyle = bodyCol;
      ctx.fillRect(bx, by, bw, bh);

      // Stepped architectural crowns & spires
      if (isLandmarkL) {
        ctx.fillStyle = bodyCol;
        ctx.fillRect(bx + 4, by - 18, bw - 8, 20);
        ctx.beginPath();
        ctx.arc(bx + bw * 0.5, by - 18, (bw - 8) * 0.48, Math.PI, 0);
        ctx.fill();
        ctx.fillStyle = isDay ? 'rgba(235, 248, 255, 0.7)' : 'rgba(185, 225, 255, 0.55)';
        ctx.fillRect(bx + bw * 0.5 - 1, by - 46, 2, 24);
      } else if (isLandmarkR) {
        ctx.strokeStyle = isDay ? 'rgba(165, 205, 240, 0.45)' : 'rgba(96, 210, 255, 0.52)';
        ctx.lineWidth = 1.4;
        for (let tier = 0; tier < 3; tier++) {
          const ty = by + tier * 58;
          ctx.beginPath();
          ctx.moveTo(bx + 2, ty);
          ctx.lineTo(bx + bw - 2, ty + 54);
          ctx.moveTo(bx + bw - 2, ty);
          ctx.lineTo(bx + 2, ty + 54);
          ctx.stroke();
        }
        ctx.fillStyle = 'rgba(255, 95, 95, 0.75)';
        ctx.fillRect(bx + bw * 0.5 - 1, by - 26, 2, 26);
      } else if (seededRand(i * 19) > 0.55) {
        const cw = Math.max(8, bw - 10);
        ctx.fillRect(bx + (bw - cw) * 0.5, by - 12, cw, 12);
        if (seededRand(i * 23) > 0.65) {
          ctx.fillRect(bx + bw * 0.5 - 1, by - 30, 1.5, 18);
        }
      }

      // Micro far window bands (ultra-crisp 2px dots & horizontal lit floor strips)
      for (let wy = by + 12; wy < waterTop - 10; wy += 6) {
        const floorLit = seededRand(wy * 3.1 + i * 17) > 0.52;
        if (!floorLit) continue;
        for (let wx = bx + 3; wx < bx + bw - 4; wx += 4) {
          if (seededRand(wx * 5.7 + wy * 2.3 + i) > 0.44) {
            ctx.fillStyle = isDay
              ? 'rgba(210, 238, 255, 0.35)'
              : isSunset
                ? 'rgba(255, 206, 138, 0.52)'
                : isRain
                  ? (seededRand(wx + i) > 0.35 ? 'rgba(175, 224, 255, 0.48)' : 'rgba(255, 210, 145, 0.44)')
                  : (seededRand(wx + i * 9) > 0.30 ? 'rgba(255, 214, 140, 0.62)' : 'rgba(130, 220, 255, 0.65)');
            ctx.fillRect(wx, wy, 2, 2.5);
          }
        }
      }
    }

    // 4. Shimmering Harbor Bay Water + Vertical Light Reflections
    const bayG = ctx.createLinearGradient(0, waterTop, 0, waterBot + 24);
    if (isDay) {
      bayG.addColorStop(0, '#4476a6');
      bayG.addColorStop(1, '#2a4d75');
    } else if (isSunset) {
      bayG.addColorStop(0, '#5a3248');
      bayG.addColorStop(0.5, '#3b243b');
      bayG.addColorStop(1, '#1e1629');
    } else if (isRain) {
      bayG.addColorStop(0, '#183047');
      bayG.addColorStop(1, '#0c1927');
    } else {
      bayG.addColorStop(0, '#101d3b');
      bayG.addColorStop(1, '#080e20');
    }
    ctx.fillStyle = bayG;
    ctx.fillRect(0, waterTop, w, waterBot - waterTop + 30);

    // Harbor shoreline promenade lights + vertical water shimmer columns
    for (let sx = 6; sx < w; sx += 7) {
      const r = seededRand(sx * 11.3);
      if (r > 0.42) {
        const col = isDay
          ? 'rgba(235, 248, 255, 0.25)'
          : isSunset
            ? 'rgba(255, 195, 118, 0.45)'
            : (r > 0.72 ? 'rgba(115, 218, 255, 0.42)' : 'rgba(255, 198, 118, 0.42)');
        ctx.fillStyle = col;
        ctx.fillRect(sx, waterTop + 1, 3, 2);
        const reflLen = 14 + r * 44;
        for (let ry = waterTop + 5; ry < Math.min(waterBot + 10, waterTop + reflLen); ry += 4) {
          ctx.fillRect(sx + (seededRand(ry + sx) - 0.5) * 2, ry, 2, 1.5);
        }
      }
    }

    // 5. Midground Haze Separating Harbor Water from Dense Foreground High-Rises
    const midMist = ctx.createLinearGradient(0, waterBot - 22, 0, waterBot + 42);
    midMist.addColorStop(0, 'rgba(0,0,0,0)');
    midMist.addColorStop(
      0.5,
      isDay ? 'rgba(186, 218, 246, 0.34)'
        : isSunset ? 'rgba(235, 138, 86, 0.26)'
          : 'rgba(38, 60, 108, 0.26)'
    );
    midMist.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = midMist;
    ctx.fillRect(0, waterBot - 22, w, 64);

    // 6. Rich Foreground Waterfront Towers (crisp architectural facades & dense micro-windows)
    const fgCount = 26;
    for (let i = 0; i < fgCount; i++) {
      const bx = Math.round((i / fgCount) * w - 16 + (seededRand(i * 19 + 4) - 0.5) * 16);
      const bw = Math.round(30 + seededRand(i * 23 + 3) * 38);
      const bh = Math.round(135 + seededRand(i * 29 + 1) * 195);
      const by = h - bh;

      const mainFill = isDay
        ? (i % 3 === 0 ? '#405875' : i % 3 === 1 ? '#364d68' : '#4d6787')
        : isSunset
          ? (i % 2 === 0 ? '#1b1424' : '#23192b')
          : isRain
            ? (i % 2 === 0 ? '#0b1626' : '#0f1d30')
            : (i % 2 === 0 ? '#080c18' : '#0d1326');
      ctx.fillStyle = mainFill;
      ctx.fillRect(bx, by, bw, bh);

      // 3D sunlit/moonlit side highlight bevel + rooftop terrace band
      const sideW = Math.max(5, Math.round(bw * 0.16));
      ctx.fillStyle = isDay ? 'rgba(170, 212, 245, 0.22)'
        : isSunset ? 'rgba(255, 145, 92, 0.12)'
          : 'rgba(115, 160, 235, 0.10)';
      ctx.fillRect(bx, by, sideW, bh);

      // Rooftop mechanical penthouse + warm roof rim
      if (seededRand(i * 31) > 0.40) {
        const pw = Math.round(bw * 0.52);
        ctx.fillStyle = mainFill;
        ctx.fillRect(bx + 6, by - 10, pw, 10);
      }
      if (!isDay && seededRand(i * 37) > 0.72) {
        ctx.fillStyle = i % 2 === 0 ? 'rgba(110, 224, 255, 0.55)' : 'rgba(255, 190, 105, 0.55)';
        ctx.fillRect(bx + 3, by + 3, bw - 6, 2);
      }

      // Crisp 2.5x3.5 px architectural windows + darkened curtain-wall bays
      const cols = Math.max(3, Math.floor((bw - 10) / 6));
      for (let wy = by + 11; wy < h - 8; wy += 7) {
        const floorBandLit = seededRand(wy * 1.9 + i * 13) > 0.36;
        if (!floorBandLit) continue;
        for (let cIdx = 0; cIdx < cols; cIdx++) {
          const wx = bx + 5 + cIdx * 6;
          const r = seededRand(wx * 9.1 + wy * 4.7 + i * 3);
          if (r > 0.42) {
            if (isDay) {
              ctx.fillStyle = r > 0.78 ? 'rgba(205, 234, 255, 0.48)' : 'rgba(130, 172, 212, 0.25)';
            } else if (isSunset) {
              ctx.fillStyle = r > 0.74 ? 'rgba(255, 218, 138, 0.85)' : 'rgba(255, 178, 95, 0.55)';
            } else if (isRain) {
              ctx.fillStyle = r > 0.76 ? 'rgba(145, 225, 255, 0.72)' : 'rgba(255, 205, 128, 0.65)';
            } else {
              ctx.fillStyle = r > 0.78
                ? 'rgba(118, 225, 255, 0.82)'
                : r > 0.58
                  ? 'rgba(255, 216, 126, 0.88)'
                  : 'rgba(235, 172, 95, 0.54)';
            }
            ctx.fillRect(wx, wy, 3, 3.5);
          }
        }
      }
    }

    cityLayerCache[mood] = c;
    return c;
  }

  function updateSkyCanvas(time, mood) {
    const ctx = skyTexObj.ctx;
    const w = 1024, h = 768;
    const g = ctx.createLinearGradient(0, 0, 0, h);
    if (mood === 'off') {
      g.addColorStop(0, '#020307');
      g.addColorStop(1, '#060914');
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
      for (let i = 0; i < 24; i++) {
        const sx = (i * 179) % w;
        const sy = (i * 97) % (h * 0.55);
        ctx.fillStyle = 'rgba(180, 205, 255, 0.22)';
        ctx.fillRect(sx, sy, 1.5, 1.5);
      }
      ctx.drawImage(buildCityLayer('off'), 0, 0, w, h);
      gl.bindTexture(gl.TEXTURE_2D, skyTexObj.tex);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, skyTexObj.canvas);
      return;
    }

    if (mood === 'day') {
      g.addColorStop(0, '#2264b8');
      g.addColorStop(0.45, '#59a4ea');
      g.addColorStop(0.76, '#b7e2ff');
      g.addColorStop(1, '#e1f2ff');
    } else if (mood === 'rainy_twilight') {
      g.addColorStop(0, '#060f1d');
      g.addColorStop(0.48, '#10243b');
      g.addColorStop(0.76, '#234460');
      g.addColorStop(1, '#122132');
    } else if (mood === 'midnight_neon') {
      g.addColorStop(0, '#030612');
      g.addColorStop(0.45, '#0b1433');
      g.addColorStop(0.74, '#1c2654');
      g.addColorStop(1, '#0d1329');
    } else {
      g.addColorStop(0, '#181e38');
      g.addColorStop(0.32, '#693450');
      g.addColorStop(0.58, '#d46046');
      g.addColorStop(0.78, '#f7a552');
      g.addColorStop(1, '#ffcf76');
    }
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, w, h);

    if (mood === 'day') {
      const sunX = w * 0.28, sunY = h * 0.22;
      const sunHalo = ctx.createRadialGradient(sunX, sunY, 16, sunX, sunY, 240);
      sunHalo.addColorStop(0, 'rgba(255, 252, 232, 0.96)');
      sunHalo.addColorStop(0.30, 'rgba(255, 240, 185, 0.40)');
      sunHalo.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = sunHalo;
      ctx.fillRect(0, 0, w, h);
      ctx.fillStyle = '#fff9df';
      ctx.beginPath();
      ctx.arc(sunX, sunY, 34, 0, Math.PI * 2);
      ctx.fill();
    } else if (mood === 'midnight_neon') {
      // Varied magnitude night stars (fine pinpoint stars)
      for (let i = 0; i < 65; i++) {
        const sx = seededRand(i * 11.7) * w;
        const sy = seededRand(i * 23.1) * (h * 0.56);
        const tw = 0.28 + 0.52 * (0.5 + 0.5 * Math.sin(time * 1.4 + i * 1.9));
        const sz = seededRand(i * 3.7) > 0.85 ? 2.2 : 1.3;
        ctx.fillStyle = `rgba(218, 234, 255, ${tw})`;
        ctx.fillRect(sx, sy, sz, sz);
      }
      // Luminous Full Moon + Atmospheric Glow + Subtle Maria Shading
      const mx = w * 0.67, my = h * 0.23;
      const halo = ctx.createRadialGradient(mx, my, 28, mx, my, 220);
      halo.addColorStop(0, 'rgba(215, 235, 255, 0.88)');
      halo.addColorStop(0.28, 'rgba(145, 188, 248, 0.34)');
      halo.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = halo;
      ctx.fillRect(0, 0, w, h);

      const moonGrad = ctx.createRadialGradient(mx - 10, my - 10, 6, mx, my, 42);
      moonGrad.addColorStop(0, '#f8fbff');
      moonGrad.addColorStop(0.75, '#e2ecfb');
      moonGrad.addColorStop(1, '#c3d5ef');
      ctx.fillStyle = moonGrad;
      ctx.beginPath();
      ctx.arc(mx, my, 38, 0, Math.PI * 2);
      ctx.fill();

      ctx.fillStyle = 'rgba(138, 160, 198, 0.22)';
      ctx.beginPath(); ctx.arc(mx - 12, my - 6, 9, 0, Math.PI * 2); ctx.fill();
      ctx.beginPath(); ctx.arc(mx + 12, my + 8, 7, 0, Math.PI * 2); ctx.fill();
      ctx.beginPath(); ctx.arc(mx + 4, my - 16, 5, 0, Math.PI * 2); ctx.fill();
    } else if (mood === 'golden_hour') {
      const sunX = w * 0.62, sunY = h * 0.64;
      const sunG = ctx.createRadialGradient(sunX, sunY, 16, sunX, sunY, 260);
      sunG.addColorStop(0, 'rgba(255, 238, 175, 0.90)');
      sunG.addColorStop(0.45, 'rgba(255, 165, 92, 0.36)');
      sunG.addColorStop(1, 'rgba(0,0,0,0)');
      ctx.fillStyle = sunG;
      ctx.fillRect(0, 0, w, h);
    }

    // Drifting multi-puff atmospheric cloud strata
    for (let i = 0; i < 6; i++) {
      const baseCx = ((i * 225 + time * (5 + i * 0.9)) % (w + 380)) - 190;
      const cy = 66 + (i % 3) * 58;
      const rgb = mood === 'day'
        ? '255, 255, 255'
        : mood === 'golden_hour'
          ? '255, 192, 136'
          : '130, 172, 220';
      const alpha = mood === 'day' ? 0.36 : mood === 'golden_hour' ? 0.25 : 0.09;
      for (let p = -1; p <= 1; p++) {
        const px = baseCx + p * 52;
        const py = cy + Math.abs(p) * 8;
        const r = p === 0 ? 86 : 64;
        ctx.save();
        ctx.translate(px, py);
        ctx.scale(2.15, 0.52);
        const cg = ctx.createRadialGradient(0, 0, 6, 0, 0, r);
        cg.addColorStop(0, `rgba(${rgb}, ${alpha})`);
        cg.addColorStop(1, `rgba(${rgb}, 0)`);
        ctx.fillStyle = cg;
        ctx.fillRect(-r, -r, r * 2, r * 2);
        ctx.restore();
      }
    }

    // Blit pre-rendered panoramic city + harbor reflection cache
    ctx.drawImage(buildCityLayer(mood), 0, 0, w, h);

    if (mood === 'rainy_twilight') {
      ctx.strokeStyle = 'rgba(200, 232, 255, 0.38)';
      ctx.lineWidth = 2.0;
      for (let r = 0; r < 68; r++) {
        const rx = ((r * 131 + time * 64) % w);
        const ry = ((r * 89 + time * 520) % (h + 60)) - 30;
        ctx.beginPath(); ctx.moveTo(rx, ry); ctx.lineTo(rx - 5, ry + 32); ctx.stroke();
      }
    }

    gl.bindTexture(gl.TEXTURE_2D, skyTexObj.tex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, skyTexObj.canvas);
  }

  function updateMonitorCanvas(time, effectiveMood) {
    const ctx = monitorTexObj.ctx;
    const w = 512, h = 320;

    if (state.screenDisplay === 'off') {
      ctx.fillStyle = '#05070b';
      ctx.fillRect(0, 0, w, h);
      gl.bindTexture(gl.TEXTURE_2D, monitorTexObj.tex);
      gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, monitorTexObj.canvas);
      return;
    }

    const bg = ctx.createLinearGradient(0, 0, w, h);
    if (effectiveMood === 'day') {
      bg.addColorStop(0, '#132038');
      bg.addColorStop(1, '#1e3252');
    } else if (effectiveMood === 'golden_hour') {
      bg.addColorStop(0, '#121322');
      bg.addColorStop(1, '#2b1833');
    } else if (effectiveMood === 'rainy_twilight') {
      bg.addColorStop(0, '#091422');
      bg.addColorStop(1, '#14273c');
    } else {
      bg.addColorStop(0, '#0b0818');
      bg.addColorStop(1, '#221238');
    }
    ctx.fillStyle = bg;
    ctx.fillRect(0, 0, w, h);

    const glow = ctx.createRadialGradient(w * 0.5, h * 0.44, 10, w * 0.5, h * 0.44, 210);
    glow.addColorStop(0, 'rgba(130, 100, 255, 0.22)');
    glow.addColorStop(1, 'rgba(0,0,0,0)');
    ctx.fillStyle = glow;
    ctx.fillRect(0, 0, w, h);

    const now = new Date();
    const hours24 = now.getHours();
    const mm = String(now.getMinutes()).padStart(2, '0');
    const timeStr = state.clock24h
      ? `${String(hours24).padStart(2, '0')}:${mm}`
      : `${String((hours24 % 12) || 12).padStart(2, '0')}:${mm} ${hours24 >= 12 ? 'PM' : 'AM'}`;
    const days = ['SUN', 'MON', 'TUE', 'WED', 'THU', 'FRI', 'SAT'];
    const months = ['JAN', 'FEB', 'MAR', 'APR', 'MAY', 'JUN', 'JUL', 'AUG', 'SEP', 'OCT', 'NOV', 'DEC'];
    const dateLine = `${days[now.getDay()]}  •  ${months[now.getMonth()]} ${now.getDate()}`;

    const mode = state.screenDisplay;
    const hasTrack = Boolean(state.media && state.media.title);

    if (mode === 'clock_only') {
      ctx.textAlign = 'center';
      ctx.fillStyle = '#f2f6ff';
      ctx.font = '700 84px "Segoe UI", system-ui, sans-serif';
      ctx.fillText(timeStr, w * 0.5, 165);
      ctx.fillStyle = 'rgba(175, 198, 242, 0.80)';
      ctx.font = '600 20px "Segoe UI", system-ui, sans-serif';
      ctx.fillText(dateLine, w * 0.5, 210);
    } else if (mode === 'clock_and_music') {
      // Top Clock + Date
      ctx.textAlign = 'center';
      ctx.fillStyle = '#f2f6ff';
      ctx.font = '700 46px "Segoe UI", system-ui, sans-serif';
      ctx.fillText(timeStr, w * 0.5, 72);
      ctx.fillStyle = 'rgba(175, 198, 242, 0.72)';
      ctx.font = '600 13px "Segoe UI", system-ui, sans-serif';
      ctx.fillText(dateLine, w * 0.5, 96);

      // Middle Now Playing Card + Album Cover Art
      drawMediaCard(ctx, 36, 114, 440, 88, hasTrack);

      // Bottom Spectrum Visualizer
      drawSpectrumBars(ctx, 44, 288, 424, 62, 22, time);
    } else if (mode === 'music_cover') {
      // Large Hero Album Cover + Track Title/Artist + Visualizer
      drawMediaCard(ctx, 34, 34, 444, 150, hasTrack, true);
      drawSpectrumBars(ctx, 44, 286, 424, 72, 22, time);
    } else {
      // visualizer only
      drawSpectrumBars(ctx, 36, 265, 440, 175, 24, time);
      ctx.textAlign = 'center';
      ctx.fillStyle = 'rgba(175, 198, 242, 0.65)';
      ctx.font = '600 13px "Segoe UI", system-ui, sans-serif';
      ctx.fillText(hasTrack ? `${state.media.title} — ${state.media.artist}` : 'AUDIO SPECTRUM', w * 0.5, 294);
    }

    gl.bindTexture(gl.TEXTURE_2D, monitorTexObj.tex);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, gl.RGBA, gl.UNSIGNED_BYTE, monitorTexObj.canvas);
  }

  function drawMediaCard(ctx, x, y, w, h, hasTrack, large = false) {
    ctx.fillStyle = 'rgba(12, 16, 28, 0.66)';
    ctx.strokeStyle = 'rgba(155, 185, 255, 0.18)';
    ctx.lineWidth = 1.5;
    ctx.beginPath();
    ctx.roundRect(x, y, w, h, 14);
    ctx.fill();
    ctx.stroke();

    const artSize = h - 20;
    const artX = x + 12;
    const artY = y + 10;

    ctx.save();
    ctx.beginPath();
    ctx.roundRect(artX, artY, artSize, artSize, 10);
    ctx.clip();
    if (coverImg) {
      ctx.drawImage(coverImg, artX, artY, artSize, artSize);
    } else {
      const vg = ctx.createLinearGradient(artX, artY, artX + artSize, artY + artSize);
      vg.addColorStop(0, '#3a4a82');
      vg.addColorStop(1, '#79466e');
      ctx.fillStyle = vg;
      ctx.fillRect(artX, artY, artSize, artSize);
      ctx.fillStyle = '#181c2e';
      ctx.beginPath();
      ctx.arc(artX + artSize * 0.5, artY + artSize * 0.5, artSize * 0.34, 0, Math.PI * 2);
      ctx.fill();
      ctx.fillStyle = '#f2c278';
      ctx.beginPath();
      ctx.arc(artX + artSize * 0.5, artY + artSize * 0.5, artSize * 0.10, 0, Math.PI * 2);
      ctx.fill();
    }
    ctx.restore();

    const tx = artX + artSize + 16;
    const maxW = w - (tx - x) - 16;
    ctx.textAlign = 'left';
    const badge = hasTrack ? (state.media.playing ? 'NOW PLAYING' : 'PAUSED') : 'LO-FI AMBIENT';
    ctx.fillStyle = state.media.playing ? '#7ae4ff' : 'rgba(175, 195, 232, 0.7)';
    ctx.font = `700 ${large ? 13 : 11}px "Segoe UI", system-ui, sans-serif`;
    ctx.fillText(badge, tx, y + (large ? 36 : 28));

    const title = hasTrack ? state.media.title : 'Chill Study Atmosphere';
    const artist = hasTrack ? (state.media.artist || 'System Media') : 'Play music to show cover art';
    ctx.fillStyle = '#f2f6ff';
    ctx.font = `700 ${large ? 22 : 16}px "Segoe UI", system-ui, sans-serif`;
    ctx.fillText(trimText(ctx, title, maxW), tx, y + (large ? 72 : 52));

    ctx.fillStyle = 'rgba(185, 205, 240, 0.78)';
    ctx.font = `500 ${large ? 16 : 13}px "Segoe UI", system-ui, sans-serif`;
    ctx.fillText(trimText(ctx, artist, maxW), tx, y + (large ? 102 : 74));
  }

  function trimText(ctx, str, maxW) {
    if (ctx.measureText(str).width <= maxW) return str;
    let out = str;
    while (out.length > 3 && ctx.measureText(out + '...').width > maxW) {
      out = out.slice(0, -1);
    }
    return out + '...';
  }

  function drawSpectrumBars(ctx, x0, baseY, totalW, maxBarH, bars, time) {
    const gap = 5;
    const barW = Math.max(4, (totalW - gap * (bars - 1)) / bars);
    const hasLiveAudio = state.audioReactive && (state.audio.rms > 0.008 || state.audio.bins.some((v) => v > 0.02));
    for (let i = 0; i < bars; i++) {
      let level;
      if (hasLiveAudio) {
        const binIdx = Math.min(15, Math.floor((i / bars) * 16));
        level = Math.min(1.0, (state.audio.bins[binIdx] || 0) * 1.25 + 0.08);
      } else {
        level = 0.14 + 0.20 * Math.pow(0.5 + 0.5 * Math.sin(time * 2.1 + i * 0.48), 2.0)
          + 0.07 * Math.sin(time * 3.7 - i * 0.9);
      }
      const bh = Math.max(6, level * maxBarH);
      const x = x0 + i * (barW + gap);
      const y = baseY - bh;
      const gradBar = ctx.createLinearGradient(0, y, 0, baseY);
      gradBar.addColorStop(0, '#6be0ff');
      gradBar.addColorStop(0.55, '#9d74ff');
      gradBar.addColorStop(1, '#ff9468');
      ctx.fillStyle = gradBar;
      ctx.beginPath();
      ctx.roundRect(x, y, barW, bh, 3.5);
      ctx.fill();
    }
  }

  // ── Draw Batch Helper ─────────────────────────────────────────────────────
  const mTmp = mat4.create();
  const mLocalTmp = mat4.create();
  const mChairParent = mat4.create();

  function submitDraw(mesh, modelMat, color, opts = {}) {
    gl.uniformMatrix4fv(roomLoc.u_model, false, modelMat);
    gl.uniform3fv(roomLoc.u_color, color);
    gl.uniform3fv(roomLoc.u_emissive, opts.emissive || [0, 0, 0]);
    gl.uniform1f(roomLoc.u_unlit, opts.unlit ? 1.0 : 0.0);
    gl.uniform1f(roomLoc.u_roughness, opts.roughness ?? 0.75);
    gl.uniform1f(roomLoc.u_uv_scale, opts.uvScale ?? 1.0);
    gl.uniform1f(roomLoc.u_rim_highlight, opts.rim ?? 0.0);
    gl.uniform3fv(roomLoc.u_rim_color, opts.rimColor || [0.42, 0.85, 1.0]);

    if (opts.tex) {
      gl.activeTexture(gl.TEXTURE0);
      gl.bindTexture(gl.TEXTURE_2D, opts.tex);
      gl.uniform1f(roomLoc.u_has_tex, 1.0);
    } else {
      gl.uniform1f(roomLoc.u_has_tex, 0.0);
    }

    gl.bindVertexArray(mesh.vao);
    gl.drawElements(gl.TRIANGLES, mesh.count, gl.UNSIGNED_SHORT, 0);
  }

  function drawObj(mesh, t, r, s, color, opts = {}) {
    mat4.fromTRS(mTmp, t, r || [0, 0, 0], s || [1, 1, 1]);
    submitDraw(mesh, mTmp, color, opts);
  }

  function drawSubObj(parentMat, mesh, t, r, s, color, opts = {}) {
    mat4.fromTRS(mLocalTmp, t, r || [0, 0, 0], s || [1, 1, 1]);
    mat4.multiply(mTmp, parentMat, mLocalTmp);
    submitDraw(mesh, mTmp, color, opts);
  }

  function drawDeskChair(cx, cz, yaw) {
    mat4.fromTRS(mChairParent, [cx, 0, cz], [0, yaw, 0], [1, 1, 1]);
    const metalCol = [0.16, 0.17, 0.20];
    const chromeCol = [0.34, 0.36, 0.40];
    const seatCol = [0.56, 0.47, 0.38];
    const backCol = [0.52, 0.44, 0.36];
    const armPadCol = [0.20, 0.19, 0.22];

    // 5-star caster wheelbase (spokes + hub + twin wheels sitting cleanly at y = 0.028)
    drawSubObj(mChairParent, cylMesh, [0, 0.085, 0], null, [0.11, 0.06, 0.11], metalCol, { roughness: 0.30 });
    for (let i = 0; i < 5; i++) {
      const a = (i / 5) * Math.PI * 2 + 0.25;
      const sx = Math.sin(a) * 0.145;
      const sz = Math.cos(a) * 0.145;
      drawSubObj(mChairParent, boxMesh, [sx, 0.065, sz], [0.08, a, 0], [0.036, 0.030, 0.29], chromeCol, { roughness: 0.26 });
      const wx = Math.sin(a) * 0.275;
      const wz = Math.cos(a) * 0.275;
      drawSubObj(mChairParent, cylMesh, [wx, 0.042, wz], null, [0.030, 0.034, 0.030], metalCol, { roughness: 0.35 });
      drawSubObj(mChairParent, cylMesh, [wx, 0.025, wz], [0, a, Math.PI * 0.5], [0.048, 0.042, 0.048], [0.10, 0.11, 0.13], { roughness: 0.45 });
    }

    // Gas-lift pneumatic cylinder + under-seat tilt mechanism housing
    drawSubObj(mChairParent, cylMesh, [0, 0.24, 0], null, [0.065, 0.30, 0.065], chromeCol, { roughness: 0.22 });
    drawSubObj(mChairParent, cylMesh, [0, 0.16, 0], null, [0.082, 0.14, 0.082], metalCol, { roughness: 0.35 });
    drawSubObj(mChairParent, boxMesh, [0, 0.40, 0.02], null, [0.22, 0.055, 0.24], metalCol, { roughness: 0.35 });

    // Sculpted rounded seat cushion + curved structural spine bracket with boucle fabric texture
    drawSubObj(mChairParent, cushionMesh, [0, 0.465, -0.01], null, [0.54, 0.095, 0.50], seatCol, { tex: fabricTex.tex, uvScale: 2.0, roughness: 0.90 });
    drawSubObj(mChairParent, bevelMesh, [0, 0.415, 0.17], null, [0.075, 0.042, 0.26], chromeCol, { roughness: 0.24 });
    drawSubObj(mChairParent, bevelMesh, [0, 0.56, 0.285], [0.16, 0, 0], [0.075, 0.32, 0.040], chromeCol, { roughness: 0.24 });
    drawSubObj(mChairParent, bevelMesh, [0, 0.72, 0.295], [0.13, 0, 0], [0.16, 0.14, 0.035], metalCol, { roughness: 0.30 });

    // Reclined rounded lumbar backrest cushion (woven upholstery + grounded rear plate)
    drawSubObj(mChairParent, cushionMesh, [0, 0.77, 0.225], [0.13, 0, 0], [0.48, 0.43, 0.095], backCol, { tex: fabricTex.tex, uvScale: 2.0, roughness: 0.90 });

    // Left & Right L-shaped armrests with softly rounded pads
    for (const side of [-1, 1]) {
      const ax = side * 0.285;
      drawSubObj(mChairParent, boxMesh, [ax * 0.76, 0.42, 0.01], null, [0.15, 0.032, 0.036], metalCol, { roughness: 0.32 });
      drawSubObj(mChairParent, boxMesh, [ax, 0.535, 0.01], null, [0.036, 0.24, 0.044], metalCol, { roughness: 0.32 });
      drawSubObj(mChairParent, armPadMesh, [ax, 0.655, -0.01], null, [0.070, 0.036, 0.28], armPadCol, { roughness: 0.70 });
    }
  }

  function drawPotBase(x, y, z, scale, potCol) {
    drawObj(potMesh, [x, y + 0.16 * scale, z], null, [0.34 * scale, 0.34 * scale, 0.34 * scale], potCol, { roughness: 0.72 });
    // Sculpted ceramic rim collar + recessed dark potting soil disc
    drawObj(cylMesh, [x, y + 0.32 * scale, z], null, [0.44 * scale, 0.045 * scale, 0.44 * scale], potCol.map((c) => Math.min(1, c * 1.06)), { roughness: 0.68 });
    drawObj(cylMesh, [x, y + 0.325 * scale, z], null, [0.38 * scale, 0.025 * scale, 0.38 * scale], [0.15, 0.10, 0.07], { roughness: 0.96 });
  }

  function drawPlant(pos, scale, potCol, stemCount = 10, seed = 0) {
    const [x, y, z] = pos;
    drawPotBase(x, y, z, scale, potCol);
    const soilY = y + 0.32 * scale;
    const stemCol = [0.22, 0.45, 0.24];

    for (let i = 0; i < stemCount; i++) {
      const frac = i / Math.max(1, stemCount);
      const ang = frac * Math.PI * 2 + seed + (i % 3) * 0.16;
      const tier = i % 3;
      const stemTilt = 0.20 + tier * 0.19;
      const stemLen = scale * (0.28 + (2 - tier) * 0.12 + ((i * 7) % 5) * 0.025);
      const sx = Math.sin(ang);
      const cz = Math.cos(ang);
      const sinT = Math.sin(stemTilt);
      const cosT = Math.cos(stemTilt);

      const baseX = x + sx * 0.045 * scale;
      const baseZ = z + cz * 0.045 * scale;
      const dirX = sx * sinT;
      const dirY = cosT;
      const dirZ = cz * sinT;

      // Slender organic green petiole stem
      drawObj(
        cylMesh,
        [baseX + dirX * stemLen * 0.5, soilY + dirY * stemLen * 0.5, baseZ + dirZ * stemLen * 0.5],
        [stemTilt, ang, 0],
        [0.017 * scale, stemLen, 0.017 * scale],
        stemCol,
        { roughness: 0.62 }
      );

      // Curved tropical leaf sprouting organically at the top of the petiole
      const tipX = baseX + dirX * stemLen;
      const tipY = soilY + dirY * stemLen;
      const tipZ = baseZ + dirZ * stemLen;
      const leafPitch = stemTilt + 0.52 + tier * 0.14;
      const leafScale = scale * (0.34 + tier * 0.05 + ((i * 5) % 4) * 0.025);
      const leafCol = tier === 0 ? [0.88, 1.0, 0.85] : tier === 1 ? [0.76, 0.92, 0.78] : [0.64, 0.82, 0.68];
      drawObj(
        leafMesh,
        [tipX, tipY, tipZ],
        [leafPitch, ang + ((i % 2 === 0) ? 0.12 : -0.12), 0],
        [leafScale * 0.95, leafScale * 1.15, leafScale],
        leafCol,
        { tex: leafTex.tex, roughness: 0.44 }
      );
    }
  }

  function drawSnakePlant(pos, scale, potCol, blades = 8, seed = 0) {
    const [x, y, z] = pos;
    drawPotBase(x, y, z, scale, potCol);
    const soilY = y + 0.315 * scale;
    for (let i = 0; i < blades; i++) {
      const ang = (i / blades) * Math.PI * 2 + seed;
      const r = (0.03 + (i % 3) * 0.025) * scale;
      const hScale = scale * (0.54 + ((i * 3) % 4) * 0.12);
      const tilt = 0.06 + (i % 3) * 0.09;
      const col = i % 2 === 0 ? [0.90, 0.98, 0.88] : [0.76, 0.90, 0.76];
      drawObj(
        bladeMesh,
        [x + Math.sin(ang) * r, soilY, z + Math.cos(ang) * r],
        [tilt, ang, 0],
        [scale * 0.72, hScale, scale * 0.72],
        col,
        { tex: bladeTex.tex, roughness: 0.42 }
      );
    }
  }

  function drawHangingPlant(pos, scale, potCol, seed = 0) {
    const [x, y, z] = pos;
    drawPotBase(x, y, z, scale, potCol);
    const soilY = y + 0.315 * scale;
    // Crown foliage above pot
    for (let i = 0; i < 7; i++) {
      const ang = (i / 7) * Math.PI * 2 + seed;
      const tilt = 0.65 + (i % 2) * 0.25;
      const s = scale * (0.34 + (i % 3) * 0.05);
      drawObj(
        leafMesh,
        [x + Math.sin(ang) * 0.11 * scale, soilY, z + Math.cos(ang) * 0.11 * scale],
        [tilt, ang, 0],
        [s, s * 1.05, s],
        [0.82, 0.96, 0.80],
        { tex: leafTex.tex, roughness: 0.45 }
      );
    }
    // Cascading trailing pothos vines draping gracefully below pot rim
    const vineAngles = [0.2, 1.35, 2.55, 3.85, 5.10];
    for (let v = 0; v < vineAngles.length; v++) {
      const ang = vineAngles[v] + seed;
      const vineLen = scale * (0.58 + (v % 3) * 0.24);
      const sx = Math.sin(ang);
      const cz = Math.cos(ang);
      const rimX = x + sx * 0.20 * scale;
      const rimZ = z + cz * 0.20 * scale;
      const rimY = soilY - 0.02 * scale;
      drawObj(
        cylMesh,
        [rimX + sx * 0.04 * scale, rimY - vineLen * 0.5, rimZ + cz * 0.04 * scale],
        [0.12, ang, 0],
        [0.013 * scale, vineLen, 0.013 * scale],
        [0.22, 0.46, 0.24],
        { roughness: 0.65 }
      );
      for (let step = 1; step <= 3; step++) {
        const f = step / 3.1;
        const ls = scale * (0.28 - step * 0.035);
        drawObj(
          leafMesh,
          [rimX + sx * 0.05 * scale, rimY - vineLen * f, rimZ + cz * 0.05 * scale],
          [Math.PI * 0.66 + (step % 2) * 0.14, ang + ((step % 2 === 0) ? 0.45 : -0.45), 0],
          [ls, ls, ls],
          [0.78, 0.94, 0.78],
          { tex: leafTex.tex, roughness: 0.45 }
        );
      }
    }
  }

  // ── Particles: Dust Motes + Coffee Steam ──────────────────────────────────
  const DUST_COUNT = 52;
  const STEAM_COUNT = 26;
  const dustData = Array.from({ length: DUST_COUNT }, (_, i) => ({
    x: -2.9 + ((i * 0.73) % 4.6),
    y: 0.4 + ((i * 0.41) % 2.4),
    z: -3.0 + ((i * 0.67) % 3.6),
    phase: i * 1.37,
    speed: 0.08 + (i % 5) * 0.03,
  }));
  const steamData = Array.from({ length: STEAM_COUNT }, (_, i) => ({
    life: i / STEAM_COUNT,
    swirl: i * 2.1,
  }));

  const pPosBuf = gl.createBuffer();
  const pSizeBuf = gl.createBuffer();
  const pAlphaBuf = gl.createBuffer();
  const pVao = gl.createVertexArray();
  gl.bindVertexArray(pVao);
  gl.bindBuffer(gl.ARRAY_BUFFER, pPosBuf);
  gl.enableVertexAttribArray(0); gl.vertexAttribPointer(0, 3, gl.FLOAT, false, 0, 0);
  gl.bindBuffer(gl.ARRAY_BUFFER, pSizeBuf);
  gl.enableVertexAttribArray(1); gl.vertexAttribPointer(1, 1, gl.FLOAT, false, 0, 0);
  gl.bindBuffer(gl.ARRAY_BUFFER, pAlphaBuf);
  gl.enableVertexAttribArray(2); gl.vertexAttribPointer(2, 1, gl.FLOAT, false, 0, 0);
  gl.bindVertexArray(null);

  // ── Interactive 3D Ray-AABB Hit Targets (Exact Mesh Bounds, Depth-Sorted) ─
  const SCREEN_DISPLAY_ORDER = ['clock_and_music', 'clock_only', 'music_cover', 'visualizer', 'off'];
  const SCREEN_DISPLAY_LABELS = {
    clock_and_music: 'Time + Cover',
    clock_only: 'Time Only',
    music_cover: 'Music Cover',
    visualizer: 'Audio Bars',
    off: 'Off',
  };

  let lastVP = mat4.create();
  const invVP = mat4.create();

  function updateHoverTarget() {
    if (!state.hovering) {
      state.hoveredTarget = null;
      hintPill.classList.remove('visible');
      return;
    }
    if (!mat4.invert(invVP, lastVP)) {
      state.hoveredTarget = null;
      hintPill.classList.remove('visible');
      return;
    }
    const ray = rayFromUV(state.mouseX, state.mouseY, invVP);
    if (!ray) {
      state.hoveredTarget = null;
      hintPill.classList.remove('visible');
      return;
    }

    const panelW = 1.52 - 0.84 * state.curtainAnim;
    const hitBoxes = [
      { id: 'monitor', min: [-0.84, 1.14, -2.79], max: [0.28, 1.74, -2.71], label: `Click: Screen (${SCREEN_DISPLAY_LABELS[state.screenDisplay] || 'Cycle'})` },
      { id: 'shelf_led', min: [-1.78, 1.70, -3.38], max: [0.68, 1.86, -3.14], label: `Click: Shelf Light (${state.shelfLedMode})` },
      { id: 'lamp', min: [-1.56, 1.35, -2.40], max: [-1.28, 1.57, -2.12], label: state.deskLamp ? 'Click: Desk Lamp Off' : 'Click: Desk Lamp On' },
      { id: 'lamp', min: [-1.67, 0.96, -2.54], max: [-1.44, 1.42, -2.30], label: state.deskLamp ? 'Click: Desk Lamp Off' : 'Click: Desk Lamp On' },
      { id: 'curtains', min: [-3.18, 0.60, -2.35], max: [-3.06, 3.12, -2.35 + panelW], label: state.curtainsOpen ? 'Click: Close Curtains' : 'Click: Open Curtains' },
      { id: 'curtains', min: [-3.18, 0.60, 0.75 - panelW], max: [-3.06, 3.12, 0.75], label: state.curtainsOpen ? 'Click: Close Curtains' : 'Click: Open Curtains' },
      { id: 'mug', min: [-1.00, 0.96, -2.24], max: [-0.85, 1.11, -2.12], label: 'Click: Steam Sip' },
    ];

    let best = null;
    let bestT = 1e6;
    for (const box of hitBoxes) {
      const t = rayIntersectsAabb(ray.ro, ray.rd, box.min, box.max);
      if (t > 0 && t < bestT) {
        best = box;
        bestT = t;
      }
    }

    state.hoveredTarget = best ? best.id : null;
    hintPill.classList.remove('visible');
  }

  bridge.onClick((click) => {
    state.mouseX = click.x;
    state.mouseY = click.y;
    state.hovering = true;
    updateHoverTarget();

    if (state.hoveredTarget === 'curtains') {
      state.curtainsOpen = !state.curtainsOpen;
      bridge.setParam('curtains_open', state.curtainsOpen);
    } else if (state.hoveredTarget === 'lamp') {
      state.deskLamp = !state.deskLamp;
      bridge.setParam('desk_lamp', state.deskLamp);
    } else if (state.hoveredTarget === 'shelf_led') {
      const idx = SHELF_LED_ORDER.indexOf(state.shelfLedMode);
      let nextIdx = (idx + 1) % SHELF_LED_ORDER.length;
      if (state.shelfLedMode === 'auto' && state.ledColAnim) {
        const cand = SHELF_LED_COLORS[SHELF_LED_ORDER[nextIdx]];
        if (cand) {
          const dist = Math.hypot(
            cand[0] - state.ledColAnim[0],
            cand[1] - state.ledColAnim[1],
            cand[2] - state.ledColAnim[2],
          );
          if (dist < 0.22) nextIdx = (nextIdx + 1) % SHELF_LED_ORDER.length;
        }
      }
      const next = SHELF_LED_ORDER[nextIdx];
      state.shelfLedMode = next;
      bridge.setParam('shelf_led', next);
    } else if (state.hoveredTarget === 'monitor') {
      const idx = SCREEN_DISPLAY_ORDER.indexOf(state.screenDisplay);
      const next = SCREEN_DISPLAY_ORDER[(idx + 1) % SCREEN_DISPLAY_ORDER.length];
      state.screenDisplay = next;
      bridge.setParam('screen_display', next);
    } else if (state.hoveredTarget === 'mug') {
      state.steamBoost = 1.0;
    }
  });

  // ── Books Layout ──────────────────────────────────────────────────────────
  const shelfBooks = [
    { pos: [-1.42, 1.98, -3.14], rot: [0, 0, 0.04], scale: [0.06, 0.24, 0.16], col: [0.58, 0.22, 0.20] },
    { pos: [-1.35, 1.97, -3.14], rot: [0, 0, 0.0], scale: [0.055, 0.22, 0.16], col: [0.20, 0.34, 0.50] },
    { pos: [-1.28, 1.99, -3.14], rot: [0, 0, -0.05], scale: [0.065, 0.26, 0.16], col: [0.74, 0.56, 0.32] },
    { pos: [-1.20, 1.97, -3.14], rot: [0, 0, 0.02], scale: [0.05, 0.21, 0.15], col: [0.28, 0.44, 0.32] },
    { pos: [-1.11, 1.98, -3.14], rot: [0, 0, -0.18], scale: [0.055, 0.23, 0.15], col: [0.76, 0.40, 0.22] },
    { pos: [-1.35, 2.48, -3.14], rot: [0, 0, 0.0], scale: [0.06, 0.24, 0.15], col: [0.22, 0.28, 0.40] },
    { pos: [-1.28, 2.47, -3.14], rot: [0, 0, 0.0], scale: [0.055, 0.21, 0.15], col: [0.76, 0.64, 0.44] },
    { pos: [-1.20, 2.49, -3.14], rot: [0, 0, -0.06], scale: [0.065, 0.25, 0.15], col: [0.46, 0.22, 0.24] },
  ];

  function resizeCanvas() {
    const dpr = 1.0;
    const w = Math.max(1, Math.floor(window.innerWidth * dpr));
    const h = Math.max(1, Math.floor(window.innerHeight * dpr));
    if (canvas.width !== w || canvas.height !== h) {
      canvas.width = w;
      canvas.height = h;
    }
    gl.viewport(0, 0, w, h);
    return dpr;
  }

  // ── Paced ~30 FPS Loop ──────────────────────────────────────────────────
  const projMat = mat4.create();
  const viewMat = mat4.create();
  let lastFrameAt = performance.now();
  let rafId = 0;

  function renderFrame(now) {
    if (state.paused) {
      rafId = 0;
      return;
    }
    const elapsedMs = now - lastFrameAt;
    if (elapsedMs < 42.0) {
      rafId = requestAnimationFrame(renderFrame);
      return;
    }
    const dt = Math.min(0.08, Math.max(0.001, elapsedMs / 1000));
    lastFrameAt = now;
    state.time += dt;

    const dpr = resizeCanvas();

    const cameraLocked = state.globalStaticCam || state.paramStaticCam || state.parallaxStrength <= 0.01;
    if (cameraLocked) {
      state.smoothMouseX += (0.5 - state.smoothMouseX) * Math.min(1, dt * 6.0);
      state.smoothMouseY += (0.5 - state.smoothMouseY) * Math.min(1, dt * 6.0);
    } else {
      state.smoothMouseX += (state.mouseX - state.smoothMouseX) * Math.min(1, dt * 5.0);
      state.smoothMouseY += (state.mouseY - state.smoothMouseY) * Math.min(1, dt * 5.0);
    }

    state.curtainAnim += ((state.curtainsOpen ? 1.0 : 0.0) - state.curtainAnim) * Math.min(1, dt * 5.5);
    state.lampAnim += ((state.deskLamp ? 1.0 : 0.0) - state.lampAnim) * Math.min(1, dt * 8.0);
    state.ledAnim += ((state.shelfLedMode !== 'off' ? 1.0 : 0.0) - state.ledAnim) * Math.min(1, dt * 8.0);
    state.steamBoost = Math.max(0, state.steamBoost - dt * 0.4);

    const effectiveMood = resolveEffectiveMood(state.mood);
    skyTick += dt;
    if (skyTick >= 0.11 || lastSkyMood !== effectiveMood) {
      skyTick = 0;
      lastSkyMood = effectiveMood;
      updateSkyCanvas(state.time, effectiveMood);
    }
    monTick += dt;
    if (monTick >= 0.11) {
      monTick = 0;
      updateMonitorCanvas(state.time, effectiveMood);
    }

    // Exterior Light Properties per Atmosphere (Direction + Range + Color)
    let extPos, extDir, extCol, extIntensity, extRange, moodLedCol, wallTint;
    const glowScale = 0.45 + 0.85 * state.cozyGlow;
    if (effectiveMood === 'off') {
      extPos = [-4.2, 2.4, -0.8];
      extDir = norm3([0.85, -0.35, 0.2]);
      extCol = [0.05, 0.06, 0.10];
      extIntensity = 0.0;
      extRange = 1.0;
      moodLedCol = [0.75, 0.45, 1.0];
      wallTint = [0.24, 0.24, 0.28];
    } else if (effectiveMood === 'day') {
      // Crisp warm-white afternoon sun pouring across desk, rug & right bookcase
      extPos = [-4.2, 2.85, -0.55];
      extDir = norm3([0.82, -0.44, 0.22]);
      extCol = [1.0, 0.96, 0.88];
      extIntensity = 2.05 * glowScale;
      extRange = 11.2;
      moodLedCol = [0.58, 0.84, 1.0];
      wallTint = [0.46, 0.44, 0.42];
    } else if (effectiveMood === 'rainy_twilight') {
      extPos = [-4.1, 2.65, -0.85];
      extDir = norm3([0.88, -0.26, 0.16]);
      extCol = [0.42, 0.66, 0.96];
      extIntensity = 1.30 * glowScale;
      extRange = 8.4;
      moodLedCol = [0.42, 0.78, 1.0];
      wallTint = [0.34, 0.37, 0.44];
    } else if (effectiveMood === 'midnight_neon') {
      // Dedicated Lunar Beam streaming down cleanly from Moon through upper window!
      extPos = [-4.2, 2.95, -1.25];
      extDir = norm3([0.76, -0.56, 0.28]);
      extCol = [0.64, 0.78, 1.0];
      extIntensity = 1.40 * glowScale;
      extRange = 9.0;
      moodLedCol = [0.78, 0.44, 1.0];
      wallTint = [0.30, 0.30, 0.42];
    } else {
      // golden_hour
      extPos = [-4.2, 2.35, -0.55];
      extDir = norm3([0.85, -0.34, 0.24]);
      extCol = [1.0, 0.62, 0.32];
      extIntensity = 1.85 * glowScale;
      extRange = 10.2;
      moodLedCol = [0.96, 0.56, 0.28];
      wallTint = [0.40, 0.34, 0.34];
    }

    const targetLedCol = state.shelfLedMode === 'off'
      ? (state.ledColAnim || moodLedCol)
      : (SHELF_LED_COLORS[state.shelfLedMode] || moodLedCol);
    if (!state.ledColAnim) {
      state.ledColAnim = targetLedCol.slice();
    } else {
      const k = Math.min(1, dt * 7.5);
      state.ledColAnim[0] += (targetLedCol[0] - state.ledColAnim[0]) * k;
      state.ledColAnim[1] += (targetLedCol[1] - state.ledColAnim[1]) * k;
      state.ledColAnim[2] += (targetLedCol[2] - state.ledColAnim[2]) * k;
    }
    const ledCol = state.ledColAnim;

    const bassBump = state.audioReactive ? state.audio.bass * 0.35 : 0;
    const lampOn = state.lampAnim * glowScale;
    const ledOn = state.ledAnim * (0.85 + bassBump * 1.2) * glowScale;
    const monOn = state.screenDisplay === 'off' ? 0.0 : (0.75 + 0.35 * state.cozyGlow);

    // Dynamic linear bounce fill (preserves right bookcase/wall readability while Lights Out drops to ~0.4%)
    const extEffective = extIntensity * (0.05 + 0.95 * state.curtainAnim);
    const roomEnergy = Math.min(1.0, extEffective * 0.42 + lampOn * 0.30 + ledOn * 0.16 + monOn * 0.10);
    const baseNight = 0.004;
    const ambSky = [
      baseNight + extCol[0] * 0.22 * roomEnergy + ledCol[0] * 0.06 * ledOn + 0.04 * lampOn,
      baseNight + extCol[1] * 0.21 * roomEnergy + ledCol[1] * 0.06 * ledOn + 0.03 * lampOn,
      baseNight * 1.3 + extCol[2] * 0.23 * roomEnergy + ledCol[2] * 0.07 * ledOn + 0.015 * lampOn,
    ];
    const ambFloor = [
      baseNight * 0.7 + extCol[0] * 0.14 * roomEnergy + 0.09 * lampOn,
      baseNight * 0.7 + extCol[1] * 0.13 * roomEnergy + 0.07 * lampOn,
      baseNight + extCol[2] * 0.14 * roomEnergy + 0.03 * lampOn,
    ];

    const parX = cameraLocked ? 0 : (state.smoothMouseX - 0.5) * 0.42 * state.parallaxStrength;
    const parY = cameraLocked ? 0 : (state.smoothMouseY - 0.5) * 0.24 * state.parallaxStrength;
    const camPos = [1.85 + parX * 0.8, 1.92 - parY * 0.6, 2.38];
    const camTarget = [-0.62 + parX * 0.35, 1.26 - parY * 0.3, -2.18];

    mat4.perspective(projMat, 47 * (Math.PI / 180), canvas.width / canvas.height, 0.1, 30.0);
    mat4.lookAt(viewMat, camPos, camTarget, [0, 1, 0]);
    mat4.multiply(lastVP, projMat, viewMat);

    updateHoverTarget();

    gl.clearColor(0.015, 0.015, 0.025, 1.0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);

    // ── Pass 1: Opaque Cozy 3D Study Room ───────────────────────────────────
    gl.useProgram(roomProg);
    gl.uniformMatrix4fv(roomLoc.u_vp, false, lastVP);
    gl.uniform1i(roomLoc.u_tex, 0);
    gl.uniform3fv(roomLoc.u_cam_pos, camPos);
    gl.uniform3fv(roomLoc.u_ambient_sky, ambSky);
    gl.uniform3fv(roomLoc.u_ambient_floor, ambFloor);

    // 1. Exterior Sun/Moon/Sky
    gl.uniform3fv(roomLoc.u_ext_pos, extPos);
    gl.uniform3fv(roomLoc.u_ext_dir, extDir);
    gl.uniform3fv(roomLoc.u_ext_color, extCol);
    gl.uniform1f(roomLoc.u_ext_intensity, extIntensity);
    gl.uniform1f(roomLoc.u_ext_range, extRange);
    gl.uniform1f(roomLoc.u_curtain_open, state.curtainAnim);

    // 2. Desk Lamp
    gl.uniform3fv(roomLoc.u_lamp_pos, [-1.42, 1.44, -2.26]);
    gl.uniform3fv(roomLoc.u_lamp_dir, norm3([0.38, -0.86, 0.20]));
    gl.uniform3fv(roomLoc.u_lamp_color, [1.0, 0.68, 0.30]);
    gl.uniform1f(roomLoc.u_lamp_on, lampOn);
    gl.uniform1f(roomLoc.u_lamp_range, 2.65);

    // 3. Under-Shelf Accent LED
    gl.uniform3fv(roomLoc.u_led_pos, [-0.55, 1.76, -3.32]);
    gl.uniform3fv(roomLoc.u_led_dir, norm3([0.0, -0.35, 0.94]));
    gl.uniform3fv(roomLoc.u_led_color, ledCol);
    gl.uniform1f(roomLoc.u_led_on, ledOn);
    gl.uniform1f(roomLoc.u_led_range, 2.45);

    // 4. Desk Monitor Forward Glow
    gl.uniform3fv(roomLoc.u_mon_pos, [-0.28, 1.44, -2.72]);
    gl.uniform3fv(roomLoc.u_mon_dir, norm3([0.0, -0.14, 0.99]));
    gl.uniform3fv(roomLoc.u_mon_color, [0.58, 0.72, 1.0]);
    gl.uniform1f(roomLoc.u_mon_on, monOn);
    gl.uniform1f(roomLoc.u_mon_range, 2.15);

    // Hardwood Floor & Woven Herringbone Area Rug
    drawObj(boxMesh, [0.4, -0.05, 0.2], null, [10.0, 0.1, 10.0], [0.85, 0.65, 0.50], { tex: woodTex.tex, uvScale: 4.5, roughness: 0.36 });
    drawObj(boxMesh, [-0.32, 0.012, -1.18], null, [3.1, 0.024, 2.35], [0.85, 0.85, 0.90], { tex: rugTex.tex, uvScale: 1.0, roughness: 0.96 });

    // Plaster Walls, Ceiling, Baseboards, Chamfered Ceiling Beam
    drawObj(boxMesh, [0.4, 2.0, -3.46], null, [10.0, 4.4, 0.12], wallTint, { tex: wallTex.tex, uvScale: 5.5, roughness: 0.95 });
    drawObj(boxMesh, [4.25, 2.0, 0.2], null, [0.12, 4.4, 10.0], wallTint.map((c) => c * 0.92), { tex: wallTex.tex, uvScale: 5.5, roughness: 0.95 });
    drawObj(boxMesh, [0.4, 4.15, 0.2], null, [10.0, 0.14, 10.0], wallTint.map((c) => c * 0.74), { tex: wallTex.tex, uvScale: 6.0, roughness: 0.94 });
    drawObj(bevelMesh, [-0.5, 3.88, -3.1], null, [9.0, 0.22, 0.24], [0.36, 0.22, 0.15], { tex: woodTex.tex, uvScale: 2.0, roughness: 0.72 });
    drawObj(boxMesh, [0.4, 0.08, -3.38], null, [9.5, 0.16, 0.06], [0.22, 0.14, 0.10], { roughness: 0.48 });
    drawObj(boxMesh, [-3.34, 0.08, 0.2], null, [0.06, 0.16, 9.5], [0.22, 0.14, 0.10], { roughness: 0.48 });

    // Left Window Wall surrounding tall 6-pane window (plaster texture)
    drawObj(boxMesh, [-3.46, 0.35, 0.2], null, [0.12, 0.70, 10.0], wallTint, { tex: wallTex.tex, uvScale: 5.5, roughness: 0.95 });
    drawObj(boxMesh, [-3.46, 3.55, 0.2], null, [0.12, 1.15, 10.0], wallTint, { tex: wallTex.tex, uvScale: 5.5, roughness: 0.95 });
    drawObj(boxMesh, [-3.46, 1.85, -3.00], null, [0.12, 2.35, 1.30], wallTint, { tex: wallTex.tex, uvScale: 3.5, roughness: 0.95 });
    drawObj(boxMesh, [-3.46, 1.85, 2.30], null, [0.12, 2.35, 3.10], wallTint, { tex: wallTex.tex, uvScale: 4.5, roughness: 0.95 });

    // Outside Skyline View (unlit glowing backdrop)
    drawObj(planeMesh, [-3.85, 1.88, -0.80], [0, Math.PI * 0.5, 0], [3.50, 2.65, 1], [1.0, 1.0, 1.0], {
      tex: skyTexObj.tex,
      unlit: true,
    });

    // Window Wood Frame, Sill, and Muntin Dividers
    const wfCol = [0.56, 0.34, 0.22];
    drawObj(boxMesh, [-3.34, 0.68, -0.80], null, [0.26, 0.06, 3.30], wfCol, { tex: woodTex.tex, roughness: 0.45 });
    drawObj(boxMesh, [-3.38, 2.98, -0.80], null, [0.14, 0.07, 3.20], wfCol);
    drawObj(boxMesh, [-3.38, 1.84, -2.36], null, [0.14, 2.30, 0.08], wfCol);
    drawObj(boxMesh, [-3.38, 1.84, 0.76], null, [0.14, 2.30, 0.08], wfCol);
    drawObj(boxMesh, [-3.38, 1.84, -1.32], null, [0.06, 2.25, 0.045], wfCol);
    drawObj(boxMesh, [-3.38, 1.84, -0.28], null, [0.06, 2.25, 0.045], wfCol);
    drawObj(boxMesh, [-3.38, 1.48, -0.80], null, [0.06, 0.04, 3.10], wfCol);
    drawObj(boxMesh, [-3.38, 2.24, -0.80], null, [0.06, 0.04, 3.10], wfCol);

    // Snake plant on windowsill + cascading hanging Pothos planter
    drawSnakePlant([-3.34, 0.71, -0.22], 0.34, [0.76, 0.38, 0.25], 8, 0.4);
    drawObj(boxMesh, [-3.15, 2.96, -3.28], null, [0.05, 0.40, 0.22], [0.28, 0.18, 0.12]);
    drawObj(cylMesh, [-2.96, 2.62, -3.12], null, [0.014, 0.64, 0.014], [0.55, 0.48, 0.40]);
    drawHangingPlant([-2.96, 2.18, -3.12], 0.54, [0.72, 0.62, 0.52], 1.1);

    // Brass Curtain Rod + Animated Pleated Curtains (meet with a narrow slit when closed, no hover highlight)
    drawObj(cylMesh, [-3.18, 3.14, -0.80], [Math.PI * 0.5, 0, 0], [0.035, 3.55, 0.035], [0.85, 0.66, 0.32], { roughness: 0.26 });
    const panelWidth = 1.52 - 0.84 * state.curtainAnim;
    const breeze = Math.sin(state.time * 1.4) * 0.014 * (0.2 + state.curtainAnim);
    drawObj(curtainMesh, [-3.12 + breeze, 1.86, -2.35 + panelWidth * 0.5], [0, Math.PI * 0.5, 0], [panelWidth, 2.52, 1.0], [0.90, 0.84, 0.78], {
      tex: curtainTex.tex,
      roughness: 0.90,
    });
    drawObj(curtainMesh, [-3.12 - breeze, 1.86, 0.75 - panelWidth * 0.5], [0, Math.PI * 0.5, 0], [panelWidth, 2.52, 1.0], [0.90, 0.84, 0.78], {
      tex: curtainTex.tex,
      roughness: 0.90,
    });

    // Vertical Wood Slat Wall Accent (x = -1.925 .. +0.825) + Clickable LED Strip
    const ledRim = state.hoveredTarget === 'shelf_led' ? 1.15 : 0.0;
    drawObj(boxMesh, [-0.55, 1.55, -3.37], null, [2.75, 2.95, 0.05], [0.75, 0.62, 0.52], { tex: slatTex.tex, uvScale: 4.0, roughness: 0.62 });
    const stripEm = state.ledAnim > 0.05 ? ledCol.map((c) => c * (0.95 + bassBump) * state.ledAnim) : [0, 0, 0];
    drawObj(boxMesh, [-0.55, 1.76, -3.33], null, [2.45, 0.03, 0.025], state.ledAnim > 0.05 ? ledCol : [0.10, 0.10, 0.12], {
      emissive: stripEm,
      rim: ledRim,
      rimColor: state.ledAnim > 0.05 ? ledCol : [0.78, 0.86, 1.0],
    });

    // Chamfered Wooden Study Desk + Drawers + Legs
    drawObj(bevelMesh, [-0.55, 0.92, -2.55], null, [2.70, 0.08, 1.05], [0.70, 0.48, 0.30], { tex: woodTex.tex, uvScale: 2.2, roughness: 0.34 });
    drawObj(bevelMesh, [-1.78, 0.45, -2.55], null, [0.10, 0.88, 0.95], [0.42, 0.28, 0.18], { tex: woodTex.tex, roughness: 0.40 });
    drawObj(bevelMesh, [0.46, 0.45, -2.55], null, [0.64, 0.88, 0.95], [0.54, 0.36, 0.22], { tex: woodTex.tex, roughness: 0.40 });
    for (let d = 0; d < 3; d++) {
      drawObj(bevelMesh, [0.46, 0.72 - d * 0.24, -2.06], null, [0.54, 0.19, 0.04], [0.64, 0.42, 0.26], { tex: woodTex.tex, roughness: 0.38 });
      drawObj(bevelMesh, [0.46, 0.72 - d * 0.24, -2.03], null, [0.14, 0.025, 0.03], [0.85, 0.70, 0.40], { roughness: 0.20 });
    }

    // Desk Mat, Mechanical Keyboard w/ Real Keycaps, Sculpted Mouse, Open Notebook
    drawObj(bevelMesh, [-0.30, 0.966, -2.26], null, [1.05, 0.012, 0.48], [0.14, 0.16, 0.22], { tex: fabricTex.tex, uvScale: 3.0, roughness: 0.92 });
    drawObj(bevelMesh, [-0.36, 0.98, -2.28], null, [0.52, 0.024, 0.19], [0.18, 0.20, 0.26], { roughness: 0.35 });
    drawObj(planeMesh, [-0.36, 0.993, -2.28], [-Math.PI * 0.5, 0, 0], [0.49, 0.16, 1.0], [1.0, 1.0, 1.0], {
      tex: kbTex.tex,
      roughness: 0.55,
      emissive: monOn > 0.1 ? [0.02, 0.025, 0.04] : [0, 0, 0],
    });
    drawObj(cushionMesh, [0.04, 0.978, -2.26], null, [0.078, 0.030, 0.125], [0.16, 0.18, 0.22], { roughness: 0.28 });
    drawObj(bevelMesh, [-1.18, 0.972, -2.22], [0, 0.22, 0], [0.26, 0.016, 0.34], [0.88, 0.83, 0.74], { roughness: 0.85 });

    // Widescreen Desk Monitor + Self-Illuminated Live Screen (beveled chassis + metallic foot)
    const monRim = state.hoveredTarget === 'monitor' ? 0.95 : 0.0;
    drawObj(bevelMesh, [-0.28, 1.10, -2.84], null, [0.10, 0.28, 0.06], [0.16, 0.17, 0.20], { roughness: 0.26 });
    drawObj(bevelMesh, [-0.28, 0.968, -2.80], null, [0.38, 0.018, 0.24], [0.18, 0.19, 0.23], { roughness: 0.24 });
    drawObj(bevelMesh, [-0.28, 1.44, -2.76], null, [1.18, 0.66, 0.045], [0.10, 0.11, 0.14], { roughness: 0.28, rim: monRim });
    drawObj(planeMesh, [-0.28, 1.44, -2.735], null, [1.11, 0.60, 1.0], [1.0, 1.0, 1.0], {
      tex: monitorTexObj.tex,
      unlit: state.screenDisplay !== 'off',
    });

    // Dual Studio Monitors (chamfered walnut cabinets, recessed woofer rings & power indicator LED)
    const spPulse = 1.0 + bassBump * 0.14;
    for (const sx of [-1.06, 0.50]) {
      drawObj(bevelMesh, [sx, 1.15, -2.74], null, [0.24, 0.36, 0.26], [0.24, 0.17, 0.14], { tex: woodTex.tex, roughness: 0.42 });
      drawObj(bevelMesh, [sx, 1.15, -2.615], null, [0.21, 0.32, 0.02], [0.12, 0.13, 0.16], { roughness: 0.38 });
      drawObj(cylMesh, [sx, 1.09, -2.602], [Math.PI * 0.5, 0, 0], [0.155, 0.015, 0.155], [0.34, 0.36, 0.40], { roughness: 0.22 });
      drawObj(cylMesh, [sx, 1.09, -2.596], [Math.PI * 0.5, 0, 0], [0.132 * spPulse, 0.02, 0.132 * spPulse], [0.09, 0.095, 0.11], { roughness: 0.26 });
      drawObj(cylMesh, [sx, 1.24, -2.602], [Math.PI * 0.5, 0, 0], [0.068, 0.018, 0.068], [0.42, 0.44, 0.48], { roughness: 0.18 });
      drawObj(cylMesh, [sx + 0.075, 1.005, -2.602], [Math.PI * 0.5, 0, 0], [0.012, 0.01, 0.012], [0.25, 0.90, 0.55], { emissive: [0.12, 0.45, 0.26] });
    }

    // Glazed Ceramic Coffee Mug on Cork Coaster + Handle
    const mugRim = state.hoveredTarget === 'mug' ? 0.95 : 0.0;
    drawObj(cylMesh, [-0.94, 0.964, -2.18], null, [0.155, 0.008, 0.155], [0.56, 0.38, 0.22], { roughness: 0.85 });
    drawObj(cylMesh, [-0.94, 1.03, -2.18], null, [0.11, 0.13, 0.11], [0.90, 0.84, 0.76], { roughness: 0.22, rim: mugRim });
    drawObj(bevelMesh, [-0.88, 1.03, -2.18], null, [0.04, 0.07, 0.022], [0.88, 0.82, 0.74], { roughness: 0.22 });
    drawObj(cylMesh, [-0.94, 1.092, -2.18], null, [0.095, 0.01, 0.095], [0.18, 0.09, 0.05], { roughness: 0.10 });

    // Articulated Brass Desk Lamp with Conical Shade & Emissive Toggle
    const lampRim = state.hoveredTarget === 'lamp' ? 1.15 : 0.0;
    drawObj(cylMesh, [-1.55, 0.975, -2.42], null, [0.22, 0.03, 0.22], [0.76, 0.58, 0.30], { roughness: 0.28, rim: lampRim });
    drawObj(cylMesh, [-1.58, 1.24, -2.45], [0.15, 0, -0.22], [0.026, 0.50, 0.026], [0.78, 0.60, 0.32], { roughness: 0.28 });
    drawObj(cylMesh, [-1.51, 1.49, -2.36], [0.36, 0, 0.42], [0.022, 0.22, 0.022], [0.78, 0.60, 0.32], { roughness: 0.28 });
    drawObj(cylMesh, [-1.42, 1.54, -2.26], null, [0.045, 0.030, 0.045], [0.76, 0.58, 0.30], { roughness: 0.26 });
    drawObj(shadeMesh, [-1.42, 1.46, -2.26], [0.22, 0, -0.24], [0.24, 0.18, 0.24], [0.22, 0.26, 0.30], {
      roughness: 0.35,
      emissive: state.lampAnim > 0.05 ? [0.95 * state.lampAnim, 0.62 * state.lampAnim, 0.24 * state.lampAnim] : [0, 0, 0],
      rim: lampRim,
    });

    // Ergonomic Sculpted Desk Chair (5-star casters, spine bracket, plush cushions, armrests)
    drawDeskChair(-0.14, -1.28, -0.36);

    // Two Chamfered Wall Shelves above desk + Books + Vintage Camera + Snake Plant
    drawObj(bevelMesh, [-0.62, 1.88, -3.22], null, [1.55, 0.045, 0.28], [0.58, 0.36, 0.22], { tex: woodTex.tex, roughness: 0.42 });
    drawObj(bevelMesh, [-0.62, 2.38, -3.22], null, [1.55, 0.045, 0.28], [0.58, 0.36, 0.22], { tex: woodTex.tex, roughness: 0.42 });
    for (const b of shelfBooks) {
      drawObj(bevelMesh, b.pos, b.rot, b.scale, b.col, { roughness: 0.82 });
    }
    drawSnakePlant([0.02, 1.90, -3.18], 0.42, [0.80, 0.44, 0.30], 7, 2.2);
    drawObj(bevelMesh, [-0.52, 2.48, -3.18], null, [0.20, 0.13, 0.10], [0.16, 0.17, 0.20], { roughness: 0.36 });
    drawObj(bevelMesh, [-0.52, 2.54, -3.18], null, [0.19, 0.032, 0.095], [0.68, 0.70, 0.75], { roughness: 0.20 });
    drawObj(cylMesh, [-0.46, 2.56, -3.18], null, [0.028, 0.022, 0.028], [0.74, 0.76, 0.82], { roughness: 0.18 });
    drawObj(cylMesh, [-0.52, 2.48, -3.12], [Math.PI * 0.5, 0, 0], [0.072, 0.042, 0.072], [0.48, 0.50, 0.56], { roughness: 0.18 });

    // Framed Artwork with Cream Matting cleanly centered on left plaster wall (x = -2.42)
    drawObj(bevelMesh, [-2.42, 2.10, -3.37], null, [0.48, 0.60, 0.04], [0.30, 0.18, 0.12], { tex: woodTex.tex, roughness: 0.42 });
    drawObj(planeMesh, [-2.42, 2.10, -3.344], null, [0.40, 0.52, 1.0], [1.0, 1.0, 1.0], {
      tex: artTex.tex,
      roughness: 0.42,
    });

    // Open Recessed Right Oak Bookcase (matte oiled oak joinery)
    const bcX = 1.62, bcZ = -3.02;
    drawObj(boxMesh, [bcX, 1.35, bcZ - 0.26], null, [1.05, 2.70, 0.06], [0.32, 0.20, 0.13], { tex: woodTex.tex, roughness: 0.68 });
    drawObj(boxMesh, [bcX - 0.50, 1.35, bcZ], null, [0.06, 2.70, 0.56], [0.46, 0.29, 0.19], { tex: woodTex.tex, roughness: 0.66 });
    drawObj(boxMesh, [bcX + 0.50, 1.35, bcZ], null, [0.06, 2.70, 0.56], [0.46, 0.29, 0.19], { tex: woodTex.tex, roughness: 0.66 });
    drawObj(boxMesh, [bcX, 2.68, bcZ], null, [1.06, 0.06, 0.58], [0.48, 0.30, 0.19], { tex: woodTex.tex, roughness: 0.66 });
    for (let s = 0; s < 4; s++) {
      drawObj(boxMesh, [bcX, 0.26 + s * 0.62, bcZ], null, [0.96, 0.045, 0.54], [0.52, 0.34, 0.21], { tex: woodTex.tex, roughness: 0.66 });
    }
    for (let i = 0; i < 6; i++) {
      drawObj(bevelMesh, [bcX - 0.34 + i * 0.075, 1.64, bcZ + 0.02], [0, 0, i === 5 ? 0.15 : 0], [0.055, 0.24, 0.22], [0.28 + (i % 3) * 0.22, 0.36, 0.52 - (i % 2) * 0.18], { roughness: 0.78 });
    }
    for (let i = 0; i < 5; i++) {
      drawObj(bevelMesh, [bcX + 0.04 + i * 0.07, 1.02, bcZ + 0.02], null, [0.055, 0.22, 0.20], [0.64 - (i % 2) * 0.2, 0.42, 0.28 + (i % 3) * 0.14], { roughness: 0.78 });
    }
    drawSnakePlant([bcX + 0.22, 2.14, bcZ + 0.04], 0.38, [0.76, 0.70, 0.62], 6, 0.8);

    // Sculpted Monstera Plants with visible organic stems & botanical leaf blades
    drawPlant([-2.72, 0.0, -2.55], 1.28, [0.78, 0.74, 0.68], 10, 0.2);
    drawPlant([2.72, 0.0, -2.32], 1.08, [0.76, 0.40, 0.26], 9, 1.7);

    // ── Pass 1.5: Window Glass Reflections + Soft Atmospheric Light Shafts ─────
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA);
    gl.depthMask(false);
    gl.useProgram(glassProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(glassProg, 'u_vp'), false, lastVP);
    mat4.fromTRS(mTmp, [-3.39, 1.84, -0.80], [0, Math.PI * 0.5, 0], [3.10, 2.26, 1.0]);
    gl.uniformMatrix4fv(gl.getUniformLocation(glassProg, 'u_model'), false, mTmp);
    const glassCol = lampOn > 0.2 ? [0.95, 0.78, 0.62] : [0.58, 0.72, 0.92];
    gl.uniform3fv(gl.getUniformLocation(glassProg, 'u_color'), glassCol);
    gl.uniform1f(gl.getUniformLocation(glassProg, 'u_alpha'), 0.14 + 0.06 * roomEnergy);
    gl.bindVertexArray(planeMesh.vao);
    gl.drawElements(gl.TRIANGLES, planeMesh.count, gl.UNSIGNED_SHORT, 0);

    // ── Pass 2: Soft Volumetric Sun/Moon Light Rays ───────────────────────────
    gl.blendFunc(gl.ONE, gl.ONE);
    gl.useProgram(beamProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(beamProg, 'u_vp'), false, lastVP);

    const openBeamAlpha = 0.036 * extIntensity * state.curtainAnim;
    const closedSlitAlpha = 0.022 * extIntensity * (1.0 - state.curtainAnim);
    if (openBeamAlpha > 0.003) {
      gl.uniform3fv(gl.getUniformLocation(beamProg, 'u_color'), extCol);
      gl.uniform1f(gl.getUniformLocation(beamProg, 'u_alpha'), openBeamAlpha);
      for (const bz of [-1.62, -0.82, -0.05]) {
        mat4.fromTRS(mTmp, [-1.45, 1.32, bz - 0.35], [-0.28, 0.16, -0.68], [3.6, 2.2, 1.0]);
        gl.uniformMatrix4fv(gl.getUniformLocation(beamProg, 'u_model'), false, mTmp);
        gl.bindVertexArray(planeMesh.vao);
        gl.drawElements(gl.TRIANGLES, planeMesh.count, gl.UNSIGNED_SHORT, 0);
      }
    }
    if (closedSlitAlpha > 0.002) {
      // Narrow sliver of light leaking between closed curtains!
      gl.uniform3fv(gl.getUniformLocation(beamProg, 'u_color'), extCol);
      gl.uniform1f(gl.getUniformLocation(beamProg, 'u_alpha'), closedSlitAlpha);
      mat4.fromTRS(mTmp, [-1.55, 1.28, -0.92], [-0.28, 0.16, -0.68], [3.4, 0.36, 1.0]);
      gl.uniformMatrix4fv(gl.getUniformLocation(beamProg, 'u_model'), false, mTmp);
      gl.bindVertexArray(planeMesh.vao);
      gl.drawElements(gl.TRIANGLES, planeMesh.count, gl.UNSIGNED_SHORT, 0);
    }

    // ── Pass 3: Rising Coffee Steam + Light-Gated Dust Motes ────────────────
    gl.useProgram(particleProg);
    gl.uniformMatrix4fv(gl.getUniformLocation(particleProg, 'u_vp'), false, lastVP);
    gl.uniform1f(gl.getUniformLocation(particleProg, 'u_dpi'), dpr);

    const dustVis = Math.max(extEffective * 0.55, lampOn * 0.25);
    if (dustVis > 0.02) {
      const dPos = new Float32Array(DUST_COUNT * 3);
      const dSize = new Float32Array(DUST_COUNT);
      const dAlpha = new Float32Array(DUST_COUNT);
      for (let i = 0; i < DUST_COUNT; i++) {
        const m = dustData[i];
        dPos[i * 3 + 0] = m.x + Math.sin(state.time * m.speed + m.phase) * 0.25;
        dPos[i * 3 + 1] = m.y + Math.cos(state.time * m.speed * 0.8 + m.phase) * 0.16;
        dPos[i * 3 + 2] = m.z + Math.sin(state.time * m.speed * 0.6 - m.phase) * 0.20;
        dSize[i] = 9.0 + (i % 4) * 3.5;
        dAlpha[i] = (0.14 + 0.22 * (0.5 + 0.5 * Math.sin(state.time * 1.4 + m.phase))) * Math.min(1.0, dustVis);
      }
      gl.uniform3fv(gl.getUniformLocation(particleProg, 'u_color'), extIntensity > 0.05 ? extCol : [1.0, 0.72, 0.4]);
      gl.bindVertexArray(pVao);
      gl.bindBuffer(gl.ARRAY_BUFFER, pPosBuf); gl.bufferData(gl.ARRAY_BUFFER, dPos, gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ARRAY_BUFFER, pSizeBuf); gl.bufferData(gl.ARRAY_BUFFER, dSize, gl.DYNAMIC_DRAW);
      gl.bindBuffer(gl.ARRAY_BUFFER, pAlphaBuf); gl.bufferData(gl.ARRAY_BUFFER, dAlpha, gl.DYNAMIC_DRAW);
      gl.drawArrays(gl.POINTS, 0, DUST_COUNT);
    }

    const sPos = new Float32Array(STEAM_COUNT * 3);
    const sSize = new Float32Array(STEAM_COUNT);
    const sAlpha = new Float32Array(STEAM_COUNT);
    const steamRate = 0.26 + state.steamBoost * 0.55;
    const steamVis = Math.max(0.20, roomEnergy);
    for (let i = 0; i < STEAM_COUNT; i++) {
      const st = steamData[i];
      st.life = (st.life + dt * steamRate) % 1.0;
      const lift = st.life;
      sPos[i * 3 + 0] = -0.94 + Math.sin(state.time * 2.2 + st.swirl + lift * 4.0) * (0.02 + lift * 0.055);
      sPos[i * 3 + 1] = 1.11 + lift * 0.44;
      sPos[i * 3 + 2] = -2.18 + Math.cos(state.time * 1.7 + st.swirl) * (0.015 + lift * 0.035);
      sSize[i] = 16.0 + lift * 36.0;
      sAlpha[i] = Math.sin(lift * Math.PI) * (0.14 + 0.14 * state.steamBoost) * steamVis;
    }
    gl.bindVertexArray(pVao);
    gl.uniform3fv(gl.getUniformLocation(particleProg, 'u_color'), [0.92, 0.94, 0.98]);
    gl.bindBuffer(gl.ARRAY_BUFFER, pPosBuf); gl.bufferData(gl.ARRAY_BUFFER, sPos, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, pSizeBuf); gl.bufferData(gl.ARRAY_BUFFER, sSize, gl.DYNAMIC_DRAW);
    gl.bindBuffer(gl.ARRAY_BUFFER, pAlphaBuf); gl.bufferData(gl.ARRAY_BUFFER, sAlpha, gl.DYNAMIC_DRAW);
    gl.drawArrays(gl.POINTS, 0, STEAM_COUNT);

    gl.depthMask(true);
    gl.disable(gl.BLEND);

    rafId = requestAnimationFrame(renderFrame);
  }

  function setPaused(paused) {
    state.paused = Boolean(paused);
    if (state.paused) {
      if (rafId) {
        cancelAnimationFrame(rafId);
        rafId = 0;
      }
      hintPill.classList.remove('visible');
    } else if (!rafId) {
      lastFrameAt = performance.now();
      rafId = requestAnimationFrame(renderFrame);
    }
  }

  bridge.onPause((paused) => setPaused(paused));
  window.addEventListener('wallper:pause', (e) => setPaused(e.detail?.paused));
  window.addEventListener('resize', resizeCanvas);

  updateSkyCanvas(0, resolveEffectiveMood(state.mood));
  updateMonitorCanvas(0, resolveEffectiveMood(state.mood));
  if (!state.paused) {
    rafId = requestAnimationFrame(renderFrame);
  }
})();
