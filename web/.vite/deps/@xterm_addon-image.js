import "./chunk-DC5AMYBS.js";

// node_modules/@xterm/addon-image/lib/addon-image.mjs
var ot = Object.create;
var ve = Object.defineProperty;
var at = Object.getOwnPropertyDescriptor;
var ht = Object.getOwnPropertyNames;
var lt = Object.getPrototypeOf;
var gt = Object.prototype.hasOwnProperty;
var L = (s5, e) => () => {
  try {
    return e || s5((e = { exports: {} }).exports, e), e.exports;
  } catch (t) {
    throw e = 0, t;
  }
};
var dt = (s5, e, t, i) => {
  if (e && typeof e == "object" || typeof e == "function") for (let A of ht(e)) !gt.call(s5, A) && A !== t && ve(s5, A, { get: () => e[A], enumerable: !(i = at(e, A)) || i.enumerable });
  return s5;
};
var R = (s5, e, t) => (t = s5 != null ? ot(lt(s5)) : {}, dt(e || !s5 || !s5.__esModule ? ve(t, "default", { value: s5, enumerable: true }) : t, s5));
var Z = L((u) => {
  "use strict";
  Object.defineProperty(u, "__esModule", { value: true });
  u.DEFAULT_FOREGROUND = u.DEFAULT_BACKGROUND = u.PALETTE_ANSI_256 = u.PALETTE_VT340_GREY = u.PALETTE_VT340_COLOR = u.normalizeHLS = u.normalizeRGB = u.nearestColorIndex = u.fromRGBA8888 = u.toRGBA8888 = u.alpha = u.blue = u.green = u.red = u.BIG_ENDIAN = void 0;
  u.BIG_ENDIAN = new Uint8Array(new Uint32Array([4278190080]).buffer)[0] === 255;
  u.BIG_ENDIAN && console.warn("BE platform detected. This version of node-sixel works only on LE properly.");
  function Fe(s5) {
    return s5 & 255;
  }
  u.red = Fe;
  function Ne(s5) {
    return s5 >>> 8 & 255;
  }
  u.green = Ne;
  function ke(s5) {
    return s5 >>> 16 & 255;
  }
  u.blue = ke;
  function ct(s5) {
    return s5 >>> 24 & 255;
  }
  u.alpha = ct;
  function f(s5, e, t, i = 255) {
    return ((i & 255) << 24 | (t & 255) << 16 | (e & 255) << 8 | s5 & 255) >>> 0;
  }
  u.toRGBA8888 = f;
  function ut(s5) {
    return [s5 & 255, s5 >> 8 & 255, s5 >> 16 & 255, s5 >>> 24];
  }
  u.fromRGBA8888 = ut;
  function mt(s5, e) {
    let t = Fe(s5), i = Ne(s5), A = ke(s5), r = Number.MAX_SAFE_INTEGER, o = -1;
    for (let n = 0; n < e.length; ++n) {
      let a = t - e[n][0], l = i - e[n][1], h = A - e[n][2], g = a * a + l * l + h * h;
      if (!g) return n;
      g < r && (r = g, o = n);
    }
    return o;
  }
  u.nearestColorIndex = mt;
  function Ie(s5, e, t) {
    return Math.max(s5, Math.min(t, e));
  }
  function ce(s5, e, t) {
    return t < 0 && (t += 1), t > 1 && (t -= 1), t * 6 < 1 ? e + (s5 - e) * 6 * t : t * 2 < 1 ? s5 : t * 3 < 2 ? e + (s5 - e) * (4 - t * 6) : e;
  }
  function _t(s5, e, t) {
    if (!t) {
      let r = Math.round(e * 255);
      return f(r, r, r);
    }
    let i = e < 0.5 ? e * (1 + t) : e + t - e * t, A = 2 * e - i;
    return f(Ie(0, 255, Math.round(ce(i, A, s5 + 1 / 3) * 255)), Ie(0, 255, Math.round(ce(i, A, s5) * 255)), Ie(0, 255, Math.round(ce(i, A, s5 - 1 / 3) * 255)));
  }
  function c(s5, e, t) {
    return (4278190080 | Math.round(t / 100 * 255) << 16 | Math.round(e / 100 * 255) << 8 | Math.round(s5 / 100 * 255)) >>> 0;
  }
  u.normalizeRGB = c;
  function Ct(s5, e, t) {
    return _t((s5 + 240 % 360) / 360, e / 100, t / 100);
  }
  u.normalizeHLS = Ct;
  u.PALETTE_VT340_COLOR = new Uint32Array([c(0, 0, 0), c(20, 20, 80), c(80, 13, 13), c(20, 80, 20), c(80, 20, 80), c(20, 80, 80), c(80, 80, 20), c(53, 53, 53), c(26, 26, 26), c(33, 33, 60), c(60, 26, 26), c(33, 60, 33), c(60, 33, 60), c(33, 60, 60), c(60, 60, 33), c(80, 80, 80)]);
  u.PALETTE_VT340_GREY = new Uint32Array([c(0, 0, 0), c(13, 13, 13), c(26, 26, 26), c(40, 40, 40), c(6, 6, 6), c(20, 20, 20), c(33, 33, 33), c(46, 46, 46), c(0, 0, 0), c(13, 13, 13), c(26, 26, 26), c(40, 40, 40), c(6, 6, 6), c(20, 20, 20), c(33, 33, 33), c(46, 46, 46)]);
  u.PALETTE_ANSI_256 = (() => {
    let s5 = [f(0, 0, 0), f(205, 0, 0), f(0, 205, 0), f(205, 205, 0), f(0, 0, 238), f(205, 0, 205), f(0, 250, 205), f(229, 229, 229), f(127, 127, 127), f(255, 0, 0), f(0, 255, 0), f(255, 255, 0), f(92, 92, 255), f(255, 0, 255), f(0, 255, 255), f(255, 255, 255)], e = [0, 95, 135, 175, 215, 255];
    for (let t = 0; t < 6; ++t) for (let i = 0; i < 6; ++i) for (let A = 0; A < 6; ++A) s5.push(f(e[t], e[i], e[A]));
    for (let t = 8; t <= 238; t += 10) s5.push(f(t, t, t));
    return new Uint32Array(s5);
  })();
  u.DEFAULT_BACKGROUND = f(0, 0, 0, 255);
  u.DEFAULT_FOREGROUND = f(255, 255, 255, 255);
});
var Ce = L((_e) => {
  "use strict";
  Object.defineProperty(_e, "__esModule", { value: true });
  _e.InWasm = pt;
  var F = (s5) => {
    if (Uint8Array.fromBase64) return Uint8Array.fromBase64(s5);
    if (typeof Buffer < "u") return Buffer.from(s5, "base64");
    let e = atob(s5), t = new Uint8Array(e.length);
    for (let i = 0; i < t.length; ++i) t[i] = e.charCodeAt(i);
    return t;
  };
  function pt(s5) {
    if (s5.d) {
      let { t: e, s: t, d: i } = s5, A, r, o = WebAssembly;
      return e === 0 ? t ? (n) => new o.Instance(r || (r = new o.Module(A || (A = F(i)))), n) : (n) => r ? o.instantiate(r, n) : o.instantiate(A || (A = F(i)), n).then((a) => (r = a.module) && a.instance) : e === 1 ? t ? () => r || (r = new o.Module(A || (A = F(i)))) : () => r ? Promise.resolve(r) : o.compile(A || (A = F(i))).then((n) => r = n) : t ? () => A || (A = F(i)) : () => Promise.resolve(A || (A = F(i)));
    }
    if (typeof _wasmCtx > "u") throw new Error('must run "inwasm"');
    _wasmCtx.add(s5);
  }
});
var fe = L((pe) => {
  "use strict";
  Object.defineProperty(pe, "__esModule", { value: true });
  var ft = Ce(), Bt = (0, ft.InWasm)({ s: 1, t: 0, d: "AGFzbQEAAAABBQFgAAF/Ag8BA2VudgZtZW1vcnkCAAEDAwIAAAcNAgNkZWMAAANlbmQAAQqLBgKZBAEKf0GIKCgCAEGgKGohAUGEKCgCACIDQaAoaiEAQYAoKAIAQQFrQXxxIgRBoChqIQUgBEEQayADSgRAIARBkChqIQMDQCABIABBA2otAABBAnQoAoAgIABBAmotAABBAnQoAoAYIABBAWotAABBAnQoAoAQIAAtAABBAnQoAoAIcnJyIgY2AgAgAUEDaiAAQQdqLQAAQQJ0KAKAICAAQQZqLQAAQQJ0KAKAGCAAQQVqLQAAQQJ0KAKAECAAQQRqLQAAQQJ0KAKACHJyciIHNgIAIAFBBmogAEELai0AAEECdCgCgCAgAEEKai0AAEECdCgCgBggAEEJai0AAEECdCgCgBAgAEEIai0AAEECdCgCgAhycnIiCDYCACABQQlqIABBD2otAABBAnQoAoAgIABBDmotAABBAnQoAoAYIABBDWotAABBAnQoAoAQIABBDGotAABBAnQoAoAIcnJyIgk2AgAgAiAGciAHciAIciAJciECIAFBDGohASAAQRBqIgAgA0kNAAsLIAAgBUkEQANAIAEgAEEDai0AAEECdCgCgCAgAEECai0AAEECdCgCgBggAEEBai0AAEECdCgCgBAgAC0AAEECdCgCgAhycnIiAzYCACACIANyIQIgAUEDaiEBIABBBGoiACAFSQ0ACwtBfyEAIAJB////B00Ef0GEKCAENgIAQYgoIAFBoChrNgIAQQAFQX8LC+0BAQR/AkBBgCgoAgAiAUGEKCgCACIAa0EFTgRAQX8hAxAADQFBgCgoAgAhAUGEKCgCACEAC0F/IQMgASAAayIBQQJIDQAgAC0AoShBAnQoAoAQIAAtAKAoQQJ0KAKACHIhAgJ/IAFBBEYEQEEDQQQgAC0AoyhBPUYbIAAtAKIoQT1GayEBC0EBIAFBA0kNABogAC0AoihBAnQoAoAYIAJyIQJBAiABQQRHDQAaIAAtAKMoQQJ0KAKAICACciECQQMLIQEgAkH///8HSw0AQQAhA0GIKCgCACIAIAI2AKAoQYgoIAAgAWo2AgALIAML" }), S = new Uint8Array("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/".split("").map((s5) => s5.charCodeAt(0))), N = new Uint32Array(1024);
  N.fill(4278190080);
  for (let s5 = 0; s5 < S.length; ++s5) N[S[s5]] = s5 << 2;
  for (let s5 = 0; s5 < S.length; ++s5) N[256 + S[s5]] = s5 >> 4 | (s5 << 4 & 255) << 8;
  for (let s5 = 0; s5 < S.length; ++s5) N[512 + S[s5]] = s5 >> 2 << 8 | (s5 << 6 & 255) << 16;
  for (let s5 = 0; s5 < S.length; ++s5) N[768 + S[s5]] = s5 << 16;
  var Qt = new Uint8Array(0), Ee = class {
    constructor(e, t, i) {
      if (this._inst = null, this._ended = true, this._bytes = 0, this.keepSize = e ?? 1048576, this.maxBytes = t ?? 4294901760, this._bytes = i ?? 32768, this._bytes > this.maxBytes || this.maxBytes > 4294901760) throw new Error("invalid byte settings");
    }
    get data8() {
      return this._inst ? this._d.subarray(0, this._m32[1282]) : Qt;
    }
    release() {
      this._inst && (this._bytes > this.keepSize ? this._inst = this._m32 = this._d = this._mem = null : (this._m32[1280] = 0, this._m32[1281] = 0, this._m32[1282] = 0));
    }
    init(e, t) {
      if (this.maxBytes = e ?? this.maxBytes, this._bytes = t ?? Math.min(this._bytes, this.maxBytes), this._bytes > this.maxBytes || this.maxBytes > 4294901760) throw Error("invalid byte settings");
      let i = this._m32, A = this._bytes + 5152;
      this._inst ? this._mem.buffer.byteLength < A && (this._mem.grow(Math.ceil((A - this._mem.buffer.byteLength) / 65536)), i = new Uint32Array(this._mem.buffer, 0), this._d = new Uint8Array(this._mem.buffer, 5152)) : (this._mem = new WebAssembly.Memory({ initial: Math.ceil(A / 65536) }), this._inst = Bt({ env: { memory: this._mem } }), i = new Uint32Array(this._mem.buffer, 0), i.set(N, 256), this._d = new Uint8Array(this._mem.buffer, 5152)), i[1280] = 0, i[1281] = 0, i[1282] = 0, this._m32 = i, this._ended = false;
    }
    _realloc(e) {
      let t = this._m32[1280] + e;
      if (this._bytes < t) {
        if (t > this.maxBytes) return -3;
        let i = this._bytes;
        for (; (i *= 2) < t; ) ;
        if (i = Math.min(i, this.maxBytes), i < t) return -3;
        if (i + 5152 > this._mem.buffer.byteLength) {
          let A = Math.ceil((i + 5152 - this._mem.buffer.byteLength) / 65536);
          this._mem.grow(A), this._m32 = new Uint32Array(this._mem.buffer, 0), this._d = new Uint8Array(this._mem.buffer, 5152);
        }
        this._bytes = i;
      }
      return 0;
    }
    put(e) {
      if (!this._inst || this._ended) return -2;
      if (this._realloc(e.length)) return -3;
      let t = this._m32;
      return this._d.set(e, t[1280]), t[1280] += e.length, t[1280] - t[1281] >= 131072 ? this._inst.exports.dec() : 0;
    }
    end() {
      return this._ended = true, this._inst ? this._inst.exports.end() : -2;
    }
    get loadedBytes() {
      return this._inst ? this._m32[1280] : 0;
    }
    get freeBytes() {
      return this._inst ? this.maxBytes - this._m32[1280] : 0;
    }
  };
  pe.default = Ee;
});
var Ge = L((Qe) => {
  "use strict";
  Object.defineProperty(Qe, "__esModule", { value: true });
  var Dt = Ce(), bt = (0, Dt.InWasm)({ s: 1, t: 0, d: "AGFzbQEAAAABCgJgAABgA39/fwACDwEDZW52Bm1lbW9yeQIAAQMDAgABBwcBA2RlYwABCAEACu4EAgwAQQBBAEGAAvwLAAveBAEJf0EAQQBBgAL8CwAgAUEXTgRAIAAgAWpBCGshCkGACCEBIAJBAnRBgAhqIQsgAEEOaiEDQf8BIQZBACECA0AgA0EBaiEHIAMtAAAiCEE/cSEAAkACQCAIQcABcSIJRQRAIABBAnQiAC0AAyEGIAAtAAIhBCAALQABIQUgAC0AACECIAchAwwBCwJAIAhB/QFLDQAgCUHAAUcNACAFQQVsIAJBA2xqIARBB2xqIAZBC2xqQT9xQQJ0IgMgBDoAAiADIAU6AAEgAyACOgAAIANBA2ogBjoAAANAIAEgAjoAACABQQNqIAY6AAAgAUECaiAEOgAAIAFBAWogBToAACABQQRqIQEgAEUEQCAHIQMMBAsgAEEBayEAIAEgC0kNAAsgByEDDAILAn8CQAJAAkAgCEH+AWsOAgABAgsgAy0AAyEEIAMtAAIhBSADLQABIQIgA0EEagwCCyADKAIBIgJBGHYhBiACQRB2IQQgAkEIdiEFIANBBWoMAQsgCUGAAUcEQCAHIAlBwABHDQEaIAQgCEEDcWpBAmshBCACIABBBHZqQQJrIQIgBSAIQQJ2QQNxakECayEFIAcMAQsgBCAAQShrIgkgAy0AASIHQQ9xamohBCACIAdBBHYgCWpqIQIgACAFakEgayEFIANBAmoLIQMgBUEFbCACQQNsaiAEQQdsaiAGQQtsakE/cUECdCIAIAQ6AAIgACAFOgABIAAgAjoAACAAQQNqIAY6AAALIAEgBjoAAyABIAQ6AAIgASAFOgABIAEgAjoAACABQQRqIQELIAMgCkkNAAsLCw==" }), Be = class {
    constructor(e) {
      this.keepSize = e, this.width = 0, this.height = 0;
    }
    decode(e) {
      this.width = e[4] << 24 | e[5] << 16 | e[6] << 8 | e[7], this.height = e[8] << 24 | e[9] << 16 | e[10] << 8 | e[11];
      let t = this.width * this.height, i = t * 4, A = e.length, r = Math.max(i, A) + (Math.min(i, A) >> 1) + 4096;
      this._inst ? this._mem.buffer.byteLength < r && (this._mem.grow(Math.ceil((r - this._mem.buffer.byteLength) / 65536)), this._d = null) : (this._mem = new WebAssembly.Memory({ initial: Math.ceil(r / 65536) }), this._inst = bt({ env: { memory: this._mem } })), this._d || (this._d = new Uint8Array(this._mem.buffer));
      let o = this._mem.buffer.byteLength - A & -256;
      return this._d.set(e, o), this._inst.exports.dec(o, A, t), this._d.subarray(1024, 1024 + i);
    }
    release() {
      this._inst && this._mem.buffer.byteLength > this.keepSize && (this._inst = this._d = this._mem = null);
    }
  };
  Qe.default = Be;
});
var Xe = L((re) => {
  "use strict";
  Object.defineProperty(re, "__esModule", { value: true });
  re.LIMITS = void 0;
  re.LIMITS = { CHUNK_SIZE: 16384, PALETTE_SIZE: 4096, MAX_WIDTH: 16384, BYTES: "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AEHAiwIgADcDAEG4iwIgADcDAEGwiwIgADcDAEGoiwIgADcDAEGgiwIgADcDAEGYiwIgADcDAEGQiwIgADcDAEGIiwIgADcDAEGAiwIgADcDAEH4igIgADcDAEHwigIgADcDAEHoigIgADcDAEHgigIgADcDAEHYigIgADcDAEHQigIgADcDAEHIigIgADcDAEHAigIgADcDAEG4igIgADcDAEGwigIgADcDAEGoigIgADcDAEGgigIgADcDAEGYigIgADcDAEGQigIgADcDAEGIigIgADcDAEGAigIgADcDAEH4iQIgADcDAEHwiQIgADcDAEHoiQIgADcDAEHgiQIgADcDAEHYiQIgADcDAEHQiQIgADcDAEHIiQIgADcDAEHAiQIgADcDAEG4iQIgADcDAEGwiQIgADcDAEGoCCgCACIEQf8AakGAAW0hCAJAIARBgQFIDQBBASEBIAhBAiAIQQJKG0EBayICQQFxIQMgBEGBAk4EQCACQX5xIQIDQCABQQl0IgdBEHJBoIkCakGwiQJBgAT8CgAAIAdBsI0CakGwiQJBgAT8CgAAIAFBAmohASACQQJrIgINAAsLIANFDQAgAUEJdEEQckGgiQJqQbCJAkGABPwKAAALAkAgBEEBSA0AIAhBASAIQQFKGyIDQQFxIQUCQCADQQFrIgdFBEBBACEBDAELIANB/v///wdxIQJBACEBA0AgAUEJdCIGQRByQbCJBmpBsIkCQYAE/AoAACAGQZAEckGwiQZqQbCJAkGABPwKAAAgAUECaiEBIAJBAmsiAg0ACwsgBQRAIAFBCXRBEHJBsIkGakGwiQJBgAT8CgAACyAEQQFIDQAgA0EBcSEFIAcEfyADQf7///8HcSECQQAhAQNAIAFBCXQiBkEQckHAiQpqQbCJAkGABPwKAAAgBkGQBHJBwIkKakGwiQJBgAT8CgAAIAFBAmohASACQQJrIgINAAsgAUEHdEEEcgVBBAshASAFBEAgAUECdEHAiQpqQbCJAkGABPwKAAALIARBAUgNACADQQFxIQUgBwR/IANB/v///wdxIQJBACEBA0AgAUEJdCIGQRByQdCJDmpBsIkCQYAE/AoAACAGQZAEckHQiQ5qQbCJAkGABPwKAAAgAUECaiEBIAJBAmsiAg0ACyABQQd0QQRyBUEECyEBIAUEQCABQQJ0QdCJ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" };
});
var Ve = L((y) => {
  "use strict";
  Object.defineProperty(y, "__esModule", { value: true });
  y.decodeAsync = y.decode = y.Decoder = y.DecoderAsync = void 0;
  var J = Z(), Q = Xe();
  function xt(s5) {
    if (typeof Buffer < "u") return Buffer.from(s5, "base64");
    let e = atob(s5), t = new Uint8Array(e.length);
    for (let i = 0; i < t.length; ++i) t[i] = e.charCodeAt(i);
    return t;
  }
  var Ze = xt(Q.LIMITS.BYTES), K, ne = new Uint32Array(), Te = class {
    constructor() {
      this.bandHandler = (e) => 1, this.modeHandler = (e) => 1;
    }
    handle_band(e) {
      return this.bandHandler(e);
    }
    mode_parsed(e) {
      return this.modeHandler(e);
    }
  }, St = { memoryLimit: 2048 * 65536, sixelColor: J.DEFAULT_FOREGROUND, fillColor: J.DEFAULT_BACKGROUND, palette: J.PALETTE_VT340_COLOR, paletteLimit: Q.LIMITS.PALETTE_SIZE, truncate: true };
  function je(s5) {
    let e = new Te(), t = { env: { handle_band: e.handle_band.bind(e), mode_parsed: e.mode_parsed.bind(e) } };
    return WebAssembly.instantiate(K || Ze, t).then((i) => (K = K || i.module, new P(s5, i.instance || i, e)));
  }
  y.DecoderAsync = je;
  var P = class {
    constructor(e, t, i) {
      if (this._PIXEL_OFFSET = Q.LIMITS.MAX_WIDTH + 4, this._canvas = ne, this._bandWidths = [], this._maxWidth = 0, this._minWidth = Q.LIMITS.MAX_WIDTH, this._lastOffset = 0, this._currentHeight = 0, this._opts = Object.assign({}, St, e), this._opts.paletteLimit > Q.LIMITS.PALETTE_SIZE) throw new Error(`DecoderOptions.paletteLimit must not exceed ${Q.LIMITS.PALETTE_SIZE}`);
      if (t) i.bandHandler = this._handle_band.bind(this), i.modeHandler = this._initCanvas.bind(this);
      else {
        let A = K || (K = new WebAssembly.Module(Ze));
        t = new WebAssembly.Instance(A, { env: { handle_band: this._handle_band.bind(this), mode_parsed: this._initCanvas.bind(this) } });
      }
      this._instance = t, this._wasm = this._instance.exports, this._chunk = new Uint8Array(this._wasm.memory.buffer, this._wasm.get_chunk_address(), Q.LIMITS.CHUNK_SIZE), this._states = new Uint32Array(this._wasm.memory.buffer, this._wasm.get_state_address(), 12), this._palette = new Uint32Array(this._wasm.memory.buffer, this._wasm.get_palette_address(), Q.LIMITS.PALETTE_SIZE), this._palette.set(this._opts.palette), this._pSrc = new Uint32Array(this._wasm.memory.buffer, this._wasm.get_p0_address()), this._wasm.init(J.DEFAULT_FOREGROUND, 0, this._opts.paletteLimit, 0);
    }
    get _fillColor() {
      return this._states[0];
    }
    get _truncate() {
      return this._states[8];
    }
    get _rasterWidth() {
      return this._states[6];
    }
    get _rasterHeight() {
      return this._states[7];
    }
    get _width() {
      return this._states[2] ? this._states[2] - 4 : 0;
    }
    get _height() {
      return this._states[3];
    }
    get _level() {
      return this._states[9];
    }
    get _mode() {
      return this._states[10];
    }
    get _paletteLimit() {
      return this._states[11];
    }
    _initCanvas(e) {
      if (e === 2) {
        let t = this.width * this.height;
        if (t > this._canvas.length) {
          if (this._opts.memoryLimit && t * 4 > this._opts.memoryLimit) throw this.release(), new Error("image exceeds memory limit");
          this._canvas = new Uint32Array(t);
        }
        this._maxWidth = this._width;
      } else if (e === 1) if (this._level === 2) {
        let t = Math.min(this._rasterWidth, Q.LIMITS.MAX_WIDTH) * this._rasterHeight;
        if (t > this._canvas.length) {
          if (this._opts.memoryLimit && t * 4 > this._opts.memoryLimit) throw this.release(), new Error("image exceeds memory limit");
          this._canvas = new Uint32Array(t);
        }
      } else this._canvas.length < 65536 && (this._canvas = new Uint32Array(65536));
      return 0;
    }
    _realloc(e, t) {
      let i = e + t;
      if (i > this._canvas.length) {
        if (this._opts.memoryLimit && i * 4 > this._opts.memoryLimit) throw this.release(), new Error("image exceeds memory limit");
        let A = new Uint32Array(Math.ceil(i / 65536) * 65536);
        A.set(this._canvas), this._canvas = A;
      }
    }
    _handle_band(e) {
      let t = this._PIXEL_OFFSET, i = this._lastOffset;
      if (this._mode === 2) {
        let A = this.height - this._currentHeight, r = 0;
        for (; r < 6 && A > 0; ) this._canvas.set(this._pSrc.subarray(t * r, t * r + e), i + e * r), r++, A--;
        this._lastOffset += e * r, this._currentHeight += r;
      } else if (this._mode === 1) {
        this._realloc(i, e * 6), this._maxWidth = Math.max(this._maxWidth, e), this._minWidth = Math.min(this._minWidth, e);
        for (let A = 0; A < 6; ++A) this._canvas.set(this._pSrc.subarray(t * A, t * A + e), i + e * A);
        this._bandWidths.push(e), this._lastOffset += e * 6, this._currentHeight += 6;
      }
      return 0;
    }
    get width() {
      return this._mode !== 1 ? this._width : Math.max(this._maxWidth, this._wasm.current_width());
    }
    get height() {
      return this._mode !== 1 ? this._height : this._wasm.current_width() ? this._bandWidths.length * 6 + this._wasm.current_height() : this._bandWidths.length * 6;
    }
    get palette() {
      return this._palette.subarray(0, this._paletteLimit);
    }
    get memoryUsage() {
      return this._canvas.byteLength + this._wasm.memory.buffer.byteLength + 8 * this._bandWidths.length;
    }
    get properties() {
      return { width: this.width, height: this.height, mode: this._mode, level: this._level, truncate: !!this._truncate, paletteLimit: this._paletteLimit, fillColor: this._fillColor, memUsage: this.memoryUsage, rasterAttributes: { numerator: this._states[4], denominator: this._states[5], width: this._rasterWidth, height: this._rasterHeight } };
    }
    init(e = this._opts.fillColor, t = this._opts.palette, i = this._opts.paletteLimit, A = this._opts.truncate) {
      this._wasm.init(this._opts.sixelColor, e, i, A ? 1 : 0), t && this._palette.set(t.subarray(0, Q.LIMITS.PALETTE_SIZE)), this._bandWidths.length = 0, this._maxWidth = 0, this._minWidth = Q.LIMITS.MAX_WIDTH, this._lastOffset = 0, this._currentHeight = 0;
    }
    decode(e, t = 0, i = e.length) {
      let A = t;
      for (; A < i; ) {
        let r = Math.min(i - A, Q.LIMITS.CHUNK_SIZE);
        this._chunk.set(e.subarray(A, A += r)), this._wasm.decode(0, r);
      }
    }
    decodeString(e, t = 0, i = e.length) {
      let A = t;
      for (; A < i; ) {
        let r = Math.min(i - A, Q.LIMITS.CHUNK_SIZE);
        for (let o = 0, n = A; o < r; ++o, ++n) this._chunk[o] = e.charCodeAt(n);
        A += r, this._wasm.decode(0, r);
      }
    }
    get data32() {
      if (this._mode === 0 || !this.width || !this.height) return ne;
      let e = this._wasm.current_width();
      if (this._mode === 2) {
        let t = this.height - this._currentHeight;
        if (t > 0) {
          let i = this._PIXEL_OFFSET, A = this._lastOffset, r = 0;
          for (; r < 6 && t > 0; ) this._canvas.set(this._pSrc.subarray(i * r, i * r + e), A + e * r), r++, t--;
          t && this._canvas.fill(this._fillColor, A + e * r);
        }
        return this._canvas.subarray(0, this.width * this.height);
      }
      if (this._mode === 1) {
        if (this._minWidth === this._maxWidth) {
          let r = false;
          if (e) if (e !== this._minWidth) r = true;
          else {
            let o = this._PIXEL_OFFSET, n = this._lastOffset;
            this._realloc(n, e * 6);
            for (let a = 0; a < 6; ++a) this._canvas.set(this._pSrc.subarray(o * a, o * a + e), n + e * a);
          }
          if (!r) return this._canvas.subarray(0, this.width * this.height);
        }
        let t = new Uint32Array(this.width * this.height);
        t.fill(this._fillColor);
        let i = 0, A = 0;
        for (let r = 0; r < this._bandWidths.length; ++r) {
          let o = this._bandWidths[r];
          for (let n = 0; n < 6; ++n) t.set(this._canvas.subarray(A, A += o), i), i += this.width;
        }
        if (e) {
          let r = this._PIXEL_OFFSET, o = this._wasm.current_height();
          for (let n = 0; n < o; ++n) t.set(this._pSrc.subarray(r * n, r * n + e), i + this.width * n);
        }
        return t;
      }
      return ne;
    }
    get data8() {
      return new Uint8ClampedArray(this.data32.buffer, 0, this.width * this.height * 4);
    }
    release() {
      this._canvas = ne, this._bandWidths.length = 0, this._maxWidth = 0, this._minWidth = Q.LIMITS.MAX_WIDTH, this._wasm.init(J.DEFAULT_FOREGROUND, 0, this._opts.paletteLimit, 0);
    }
  };
  y.Decoder = P;
  function Mt(s5, e) {
    let t = new P(e);
    return t.init(), typeof s5 == "string" ? t.decodeString(s5) : t.decode(s5), { width: t.width, height: t.height, data32: t.data32, data8: t.data8 };
  }
  y.decode = Mt;
  async function Tt(s5, e) {
    let t = await je(e);
    return t.init(), typeof s5 == "string" ? t.decodeString(s5) : t.decode(s5), { width: t.width, height: t.height, data32: t.data32, data8: t.data8 };
  }
  y.decodeAsync = Tt;
});
function G(s5) {
  return { dispose: s5 };
}
var H = class {
  constructor() {
    this._disposables = /* @__PURE__ */ new Set();
    this._isDisposed = false;
  }
  get isDisposed() {
    return this._isDisposed;
  }
  add(e) {
    return this._isDisposed ? e.dispose() : this._disposables.add(e), e;
  }
  dispose() {
    if (!this._isDisposed) {
      this._isDisposed = true;
      for (let e of this._disposables) e.dispose();
      this._disposables.clear();
    }
  }
  clear() {
    for (let e of this._disposables) e.dispose();
    this._disposables.clear();
  }
};
var k = class {
  constructor() {
    this._store = new H();
  }
  dispose() {
    this._store.dispose();
  }
  _register(e) {
    return this._store.add(e);
  }
};
k.None = Object.freeze({ dispose() {
} });
var z = class {
  constructor() {
    this._isDisposed = false;
  }
  get value() {
    return this._isDisposed ? void 0 : this._value;
  }
  set value(e) {
    var _a;
    this._isDisposed || e === this._value || ((_a = this._value) == null ? void 0 : _a.dispose(), this._value = e);
  }
  clear() {
    this.value = void 0;
  }
  dispose() {
    var _a;
    this._isDisposed = true, (_a = this._value) == null ? void 0 : _a.dispose(), this._value = void 0;
  }
};
var X = class {
  constructor() {
    this._listeners = [];
    this._disposed = false;
  }
  get event() {
    return this._event ? this._event : (this._event = (e, t, i) => {
      if (this._disposed) return G(() => {
      });
      let A = { fn: e, thisArgs: t };
      this._listeners = this._listeners.slice(), this._listeners.push(A);
      let r = G(() => {
        let o = this._listeners.indexOf(A);
        o !== -1 && (this._listeners = this._listeners.slice(), this._listeners.splice(o, 1));
      });
      return i && (Array.isArray(i) ? i.push(r) : i.add(r)), r;
    }, this._event);
  }
  fire(e) {
    if (this._disposed || !this._listeners.length) return;
    if (this._listeners.length === 1) {
      this._listeners[0].fn.call(this._listeners[0].thisArgs, e);
      return;
    }
    let t = this._listeners;
    for (let i = 0, A = t.length; i < A; ++i) t[i].fn.call(t[i].thisArgs, e);
  }
  dispose() {
    this._disposed || (this._disposed = true, this._listeners.length = 0);
  }
};
var It;
((A) => {
  function s5(r, o) {
    return r((n) => o.fire(n));
  }
  A.forward = s5;
  function e(r, o) {
    return (n, a, l) => r((h) => n.call(a, o(h)), void 0, l);
  }
  A.map = e;
  function t(...r) {
    return (o, n, a) => {
      let l = new H();
      for (let h of r) l.add(h((g) => o.call(n, g)));
      return a && (Array.isArray(a) ? a.push(l) : a.add(l)), l;
    };
  }
  A.any = t;
  function i(r, o, n) {
    return o(n), r((a) => o(a));
  }
  A.runAndSubscribe = i;
})(It || (It = {}));
var ue = R(Z());
var D = class s extends k {
  constructor(t) {
    super();
    this._terminal = t;
    this._layers = /* @__PURE__ */ new Map();
    this._optionsRefresh = this._register(new z());
    this._oldOpen = this._terminal._core.open, this._terminal._core.open = (i) => {
      var _a;
      (_a = this._oldOpen) == null ? void 0 : _a.call(this._terminal._core, i), this._open();
    }, this._terminal._core.screenElement && this._open(), this._optionsRefresh.value = this._terminal._core.optionsService.onOptionChange((i) => {
      var _a;
      i === "fontSize" && (this.rescaleCanvas(), (_a = this._renderService) == null ? void 0 : _a.refreshRows(0, this._terminal.rows));
    }), this._register(G(() => {
      var _a;
      this.removeLayerFromDom(), this.removeLayerFromDom("bottom"), this._terminal._core && this._oldOpen && (this._terminal._core.open = this._oldOpen, this._oldOpen = void 0), this._renderService && this._oldSetRenderer && (this._renderService.setRenderer = this._oldSetRenderer, this._oldSetRenderer = void 0), this._renderService = void 0, this._layers.clear(), (_a = this._placeholderBitmap) == null ? void 0 : _a.close(), this._placeholderBitmap = void 0, this._placeholder = void 0;
    }));
  }
  get canvas() {
    var _a;
    return (_a = this._layers.get("top")) == null ? void 0 : _a.canvas;
  }
  static createCanvas(t, i, A) {
    let r = (t ?? document).createElement("canvas");
    return r.width = i | 0, r.height = A | 0, r;
  }
  static createImageData(t, i, A, r) {
    if (typeof ImageData != "function") {
      let o = t.createImageData(i, A);
      return r && o.data.set(new Uint8ClampedArray(r, 0, i * A * 4)), o;
    }
    return r ? new ImageData(new Uint8ClampedArray(r, 0, i * A * 4), i, A) : new ImageData(i, A);
  }
  static createImageBitmap(t) {
    return typeof createImageBitmap != "function" ? Promise.resolve(void 0) : createImageBitmap(t);
  }
  showPlaceholder(t) {
    var _a, _b;
    t ? !this._placeholder && this.cellSize.height !== -1 && this._createPlaceHolder(Math.max(this.cellSize.height + 1, 24)) : ((_a = this._placeholderBitmap) == null ? void 0 : _a.close(), this._placeholderBitmap = void 0, this._placeholder = void 0), (_b = this._renderService) == null ? void 0 : _b.refreshRows(0, this._terminal.rows);
  }
  get dimensions() {
    return this._terminal.dimensions;
  }
  get cellSize() {
    var _a, _b;
    return { width: ((_a = this.dimensions) == null ? void 0 : _a.css.cell.width) || -1, height: ((_b = this.dimensions) == null ? void 0 : _b.css.cell.height) || -1 };
  }
  clearLines(t, i, A) {
    var _a, _b, _c, _d, _e;
    let r = t * (((_a = this.dimensions) == null ? void 0 : _a.css.cell.height) || 0), o = ((_b = this.dimensions) == null ? void 0 : _b.css.canvas.width) || 0, n = (i + 1 - t) * (((_c = this.dimensions) == null ? void 0 : _c.css.cell.height) || 0);
    (!A || A === "top") && ((_d = this._layers.get("top")) == null ? void 0 : _d.clearRect(0, r, o, n)), (!A || A === "bottom") && ((_e = this._layers.get("bottom")) == null ? void 0 : _e.clearRect(0, r, o, n));
  }
  clearAll(t) {
    if (!t || t === "top") {
      let i = this._layers.get("top");
      i == null ? void 0 : i.clearRect(0, 0, i.canvas.width, i.canvas.height);
    }
    if (!t || t === "bottom") {
      let i = this._layers.get("bottom");
      i == null ? void 0 : i.clearRect(0, 0, i.canvas.width, i.canvas.height);
    }
  }
  draw(t, i, A, r, o = 1) {
    let n = this._layers.get(t.layer);
    if (!n) return;
    let { width: a, height: l } = this.cellSize;
    if (a === -1 || l === -1) return;
    this._rescaleImage(t, a, l);
    let h = t.actual, g = Math.ceil(h.width / a), d = i % g * a, m = Math.floor(i / g) * l, I = A * a, C = r * l, p = o * a + d > h.width ? h.width - d : o * a, _ = m + l > h.height ? h.height - m : l;
    n.drawImage(h, Math.floor(d), Math.floor(m), Math.ceil(p), Math.ceil(_), Math.floor(I), Math.floor(C), Math.ceil(p), Math.ceil(_));
  }
  extractTile(t, i) {
    let { width: A, height: r } = this.cellSize;
    if (A === -1 || r === -1) return;
    this._rescaleImage(t, A, r);
    let o = t.actual, n = Math.ceil(o.width / A), a = i % n * A, l = Math.floor(i / n) * r, h = A + a > o.width ? o.width - a : A, g = l + r > o.height ? o.height - l : r, d = s.createCanvas(this.document, h, g), m = d.getContext("2d");
    if (m) return m.drawImage(o, Math.floor(a), Math.floor(l), Math.floor(h), Math.floor(g), 0, 0, Math.floor(h), Math.floor(g)), d;
  }
  drawPlaceholder(t, i, A = 1) {
    let r = this._layers.get("top");
    if (r) {
      let { width: o, height: n } = this.cellSize;
      if (o === -1 || n === -1 || (this._placeholder ? n >= this._placeholder.height && this._createPlaceHolder(n + 1) : this._createPlaceHolder(Math.max(n + 1, 24)), !this._placeholder)) return;
      r.drawImage(this._placeholderBitmap ?? this._placeholder, t * o, i * n % 2 ? 0 : 1, o * A, n, t * o, i * n, o * A, n);
    }
  }
  rescaleCanvas() {
    var _a, _b;
    let t = ((_a = this.dimensions) == null ? void 0 : _a.css.canvas.width) || 0, i = ((_b = this.dimensions) == null ? void 0 : _b.css.canvas.height) || 0;
    for (let A of this._layers.values()) (A.canvas.width !== t || A.canvas.height !== i) && (A.canvas.width = t, A.canvas.height = i);
  }
  _rescaleImage(t, i, A) {
    if (i === t.actualCellSize.width && A === t.actualCellSize.height) return;
    let { width: r, height: o } = t.origCellSize;
    if (i === r && A === o) {
      t.actual = t.orig, t.actualCellSize.width = r, t.actualCellSize.height = o;
      return;
    }
    let n = s.createCanvas(this.document, Math.ceil(t.orig.width * i / r), Math.ceil(t.orig.height * A / o)), a = n.getContext("2d");
    a && (a.drawImage(t.orig, 0, 0, n.width, n.height), t.actual = n, t.actualCellSize.width = i, t.actualCellSize.height = A);
  }
  _open() {
    this._renderService = this._terminal._core._renderService, this._oldSetRenderer = this._renderService.setRenderer.bind(this._renderService), this._renderService.setRenderer = (t) => {
      var _a;
      for (let i of [...this._layers.keys()]) this.removeLayerFromDom(i);
      (_a = this._oldSetRenderer) == null ? void 0 : _a.call(this._renderService, t);
    };
  }
  insertLayerToDom(t = "top") {
    var _a, _b;
    if (!this.document || !this._terminal._core.screenElement) {
      console.warn("image addon: cannot insert output canvas to DOM, missing document or screenElement");
      return;
    }
    if (this._layers.has(t)) return;
    let i = s.createCanvas(this.document, ((_a = this.dimensions) == null ? void 0 : _a.css.canvas.width) || 0, ((_b = this.dimensions) == null ? void 0 : _b.css.canvas.height) || 0);
    i.classList.add(`xterm-image-layer-${t}`);
    let A = this._terminal._core.screenElement;
    A.style.isolation = "isolate", t === "bottom" ? (i.style.zIndex = "-1", A.insertBefore(i, A.firstChild)) : (i.style.zIndex = "0", A.appendChild(i));
    let r = i.getContext("2d", { alpha: true });
    if (!r) {
      i.remove();
      return;
    }
    this._layers.set(t, r), this.clearAll(t);
  }
  removeLayerFromDom(t = "top") {
    let i = this._layers.get(t);
    i && (i.canvas.remove(), this._layers.delete(t));
  }
  hasLayer(t) {
    return this._layers.has(t);
  }
  _createPlaceHolder(t = 24) {
    var _a;
    (_a = this._placeholderBitmap) == null ? void 0 : _a.close(), this._placeholderBitmap = void 0;
    let i = 32, A = s.createCanvas(this.document, i, t), r = A.getContext("2d", { alpha: false });
    if (!r) return;
    let o = s.createImageData(r, i, t), n = new Uint32Array(o.data.buffer), a = (0, ue.toRGBA8888)(0, 0, 0), l = (0, ue.toRGBA8888)(255, 255, 255);
    n.fill(a);
    for (let d = 0; d < t; ++d) {
      let m = d % 2, I = d * i;
      for (let C = 0; C < i; C += 2) n[I + C + m] = l;
    }
    r.putImageData(o, 0, 0);
    let h = screen.width + i - 1 & ~(i - 1) || 4096;
    this._placeholder = s.createCanvas(this.document, h, t);
    let g = this._placeholder.getContext("2d", { alpha: false });
    if (!g) {
      this._placeholder = void 0;
      return;
    }
    for (let d = 0; d < h; d += i) g.drawImage(A, d, 0);
    s.createImageBitmap(this._placeholder).then((d) => this._placeholderBitmap = d);
  }
  get document() {
    var _a;
    return (_a = this._terminal._core._coreBrowserService) == null ? void 0 : _a.window.document;
  }
};
function He(s5) {
  return s5 > 65535 ? (s5 -= 65536, String.fromCharCode((s5 >> 10) + 55296) + String.fromCharCode(s5 % 1024 + 56320)) : String.fromCharCode(s5);
}
var j = class s2 {
  constructor() {
    this.fg = 0;
    this.bg = 0;
    this.extended = new U();
  }
  static toColorRGB(e) {
    return [e >>> 16 & 255, e >>> 8 & 255, e & 255];
  }
  static fromColorRGB(e) {
    return (e[0] & 255) << 16 | (e[1] & 255) << 8 | e[2] & 255;
  }
  clone() {
    let e = new s2();
    return e.fg = this.fg, e.bg = this.bg, e.extended = this.extended.clone(), e;
  }
  isInverse() {
    return this.fg & 67108864;
  }
  isBold() {
    return this.fg & 134217728;
  }
  isUnderline() {
    return this.hasExtendedAttrs() && this.extended.underlineStyle !== 0 ? 1 : this.fg & 268435456;
  }
  isBlink() {
    return this.fg & 536870912;
  }
  isInvisible() {
    return this.fg & 1073741824;
  }
  isItalic() {
    return this.bg & 67108864;
  }
  isDim() {
    return this.bg & 134217728;
  }
  isStrikethrough() {
    return this.fg & 2147483648;
  }
  isProtected() {
    return this.bg & 536870912;
  }
  isOverline() {
    return this.bg & 1073741824;
  }
  getFgColorMode() {
    return this.fg & 50331648;
  }
  getBgColorMode() {
    return this.bg & 50331648;
  }
  isFgRGB() {
    return (this.fg & 50331648) === 50331648;
  }
  isBgRGB() {
    return (this.bg & 50331648) === 50331648;
  }
  isFgPalette() {
    return (this.fg & 50331648) === 16777216 || (this.fg & 50331648) === 33554432;
  }
  isBgPalette() {
    return (this.bg & 50331648) === 16777216 || (this.bg & 50331648) === 33554432;
  }
  isFgDefault() {
    return (this.fg & 50331648) === 0;
  }
  isBgDefault() {
    return (this.bg & 50331648) === 0;
  }
  isAttributeDefault() {
    return this.fg === 0 && this.bg === 0;
  }
  getFgColor() {
    switch (this.fg & 50331648) {
      case 16777216:
      case 33554432:
        return this.fg & 255;
      case 50331648:
        return this.fg & 16777215;
      default:
        return -1;
    }
  }
  getBgColor() {
    switch (this.bg & 50331648) {
      case 16777216:
      case 33554432:
        return this.bg & 255;
      case 50331648:
        return this.bg & 16777215;
      default:
        return -1;
    }
  }
  hasExtendedAttrs() {
    return this.bg & 268435456;
  }
  updateExtended() {
    this.extended.isEmpty() ? this.bg &= -268435457 : this.bg |= 268435456;
  }
  getUnderlineColor() {
    if (this.bg & 268435456 && ~this.extended.underlineColor) switch (this.extended.underlineColor & 50331648) {
      case 16777216:
      case 33554432:
        return this.extended.underlineColor & 255;
      case 50331648:
        return this.extended.underlineColor & 16777215;
      default:
        return this.getFgColor();
    }
    return this.getFgColor();
  }
  getUnderlineColorMode() {
    return this.bg & 268435456 && ~this.extended.underlineColor ? this.extended.underlineColor & 50331648 : this.getFgColorMode();
  }
  isUnderlineColorRGB() {
    return this.bg & 268435456 && ~this.extended.underlineColor ? (this.extended.underlineColor & 50331648) === 50331648 : this.isFgRGB();
  }
  isUnderlineColorPalette() {
    return this.bg & 268435456 && ~this.extended.underlineColor ? (this.extended.underlineColor & 50331648) === 16777216 || (this.extended.underlineColor & 50331648) === 33554432 : this.isFgPalette();
  }
  isUnderlineColorDefault() {
    return this.bg & 268435456 && ~this.extended.underlineColor ? (this.extended.underlineColor & 50331648) === 0 : this.isFgDefault();
  }
  getUnderlineStyle() {
    return this.fg & 268435456 ? this.bg & 268435456 ? this.extended.underlineStyle : 1 : 0;
  }
  getUnderlineVariantOffset() {
    return this.extended.underlineVariantOffset;
  }
};
var U = class s3 {
  constructor(e = 0, t = 0) {
    this._ext = 0;
    this._urlId = 0;
    this._ext = e, this._urlId = t;
  }
  get ext() {
    return this._urlId ? this._ext & -469762049 | this.underlineStyle << 26 : this._ext;
  }
  set ext(e) {
    this._ext = e;
  }
  get underlineStyle() {
    return this._urlId ? 5 : (this._ext & 469762048) >> 26;
  }
  set underlineStyle(e) {
    this._ext &= -469762049, this._ext |= e << 26 & 469762048;
  }
  get underlineColor() {
    return this._ext & 67108863;
  }
  set underlineColor(e) {
    this._ext &= -67108864, this._ext |= e & 67108863;
  }
  get urlId() {
    return this._urlId;
  }
  set urlId(e) {
    this._urlId = e;
  }
  get underlineVariantOffset() {
    let e = (this._ext & 3758096384) >> 29;
    return e < 0 ? e ^ 4294967288 : e;
  }
  set underlineVariantOffset(e) {
    this._ext &= 536870911, this._ext |= e << 29 & 3758096384;
  }
  clone() {
    return new s3(this._ext, this._urlId);
  }
  isEmpty() {
    return this.underlineStyle === 0 && this._urlId === 0 && this.payload === void 0;
  }
};
var V = class s4 extends j {
  constructor() {
    super(...arguments);
    this.content = 0;
    this.fg = 0;
    this.bg = 0;
    this.extended = new U();
    this.combinedData = "";
  }
  static fromCharData(t) {
    let i = new s4();
    return i.setFromCharData(t), i;
  }
  isCombined() {
    return this.content & 2097152;
  }
  getWidth() {
    return this.content >> 22;
  }
  getChars() {
    return this.content & 2097152 ? this.combinedData : this.content & 2097151 ? He(this.content & 2097151) : "";
  }
  getCode() {
    return this.isCombined() ? this.combinedData.charCodeAt(this.combinedData.length - 1) : this.content & 2097151;
  }
  setFromCharData(t) {
    this.fg = t[0], this.bg = 0;
    let i = false;
    if (t[1].length > 2) i = true;
    else if (t[1].length === 2) {
      let A = t[1].charCodeAt(0);
      if (55296 <= A && A <= 56319) {
        let r = t[1].charCodeAt(1);
        56320 <= r && r <= 57343 ? this.content = (A - 55296) * 1024 + r - 56320 + 65536 | t[2] << 22 : i = true;
      } else i = true;
    } else this.content = t[1].charCodeAt(0) | t[2] << 22;
    i && (this.combinedData = t[1], this.content = 2097152 | t[2] << 22);
  }
  getAsCharData() {
    return [this.fg, this.getChars(), this.getWidth(), this.getCode()];
  }
  attributesEquals(t) {
    if (this.getFgColorMode() !== t.getFgColorMode() || this.getFgColor() !== t.getFgColor() || this.getBgColorMode() !== t.getBgColorMode() || this.getBgColor() !== t.getBgColor() || this.isInverse() !== t.isInverse() || this.isBold() !== t.isBold() || this.isUnderline() !== t.isUnderline()) return false;
    if (this.isUnderline()) {
      if (this.getUnderlineStyle() !== t.getUnderlineStyle()) return false;
      let i = this.isUnderlineColorDefault(), A = t.isUnderlineColorDefault();
      if (!(i && A) && (i !== A || this.getUnderlineColor() !== t.getUnderlineColor() || this.getUnderlineColorMode() !== t.getUnderlineColorMode())) return false;
    }
    return !(this.isOverline() !== t.isOverline() || this.isBlink() !== t.isBlink() || this.isInvisible() !== t.isInvisible() || this.isItalic() !== t.isItalic() || this.isDim() !== t.isDim() || this.isStrikethrough() !== t.isStrikethrough());
  }
};
var b = { width: 7, height: 14 };
var w = class {
  constructor(e = -1, t = -1) {
    this.imageId = e;
    this.tileId = t;
  }
};
var $ = class {
  constructor(e, t, i) {
    this._terminal = e;
    this._renderer = t;
    this._opts = i;
    this._images = /* @__PURE__ */ new Map();
    this._lastId = 0;
    this._lowestId = 0;
    this._fullyCleared = false;
    this._needsFullClear = false;
    this._pixelLimit = 25e5;
    this._workCell = new V();
    try {
      this.setLimit(this._opts.storageLimit);
    } catch (A) {
      A instanceof Error && console.error(A.message), console.warn(`storageLimit is set to ${this.getLimit()} MB`);
    }
    this._viewportMetrics = { cols: this._terminal.cols, rows: this._terminal.rows };
  }
  dispose() {
    this.reset();
  }
  reset() {
    var _a;
    for (let e of this._images.values()) (_a = e.marker) == null ? void 0 : _a.dispose();
    this._images.clear(), this._renderer.clearAll();
  }
  getLimit() {
    return this._pixelLimit * 4 / 1e6;
  }
  setLimit(e) {
    if (e < 0.5 || e > 1e3) throw RangeError("invalid storageLimit, should be at least 0.5 MB and not exceed 1G");
    this._pixelLimit = e / 4 * 1e6 >>> 0, this._evictOldest(0);
  }
  getUsage() {
    return this._getStoredPixels() * 4 / 1e6;
  }
  _getStoredPixels() {
    let e = 0;
    for (let t of this._images.values()) t.orig && (e += t.orig.width * t.orig.height, t.actual && t.actual !== t.orig && (e += t.actual.width * t.actual.height));
    return e;
  }
  _delImg(e) {
    var _a;
    let t = this._images.get(e);
    t && (this._images.delete(e), window.ImageBitmap && t.orig instanceof ImageBitmap && t.orig.close(), (_a = this.onImageDeleted) == null ? void 0 : _a.call(this, e));
  }
  wipeAlternate() {
    var _a;
    let e = [];
    for (let [t, i] of this._images.entries()) i.bufferType === "alternate" && ((_a = i.marker) == null ? void 0 : _a.dispose(), e.push(t));
    for (let t of e) this._delImg(t);
    this._needsFullClear = true, this._fullyCleared = false;
  }
  deleteImage(e) {
    var _a;
    let t = this._images.get(e);
    t && ((_a = t.marker) == null ? void 0 : _a.dispose(), this._delImg(e));
  }
  addImage(e, t) {
    var _a, _b;
    this._evictOldest(e.width * e.height);
    let i = this._renderer.cellSize;
    (i.width === -1 || i.height === -1) && (i = b);
    let A = Math.ceil(e.width / i.width), r = Math.ceil(e.height / i.height), o = ++this._lastId, n = this._terminal._core.buffer, a = this._terminal.cols, l = this._terminal.rows, h = n.x, g = n.y, d = h, m = 0;
    t.scrolling || (n.x = 0, n.y = 0, d = 0), this._terminal._core._inputHandler._dirtyRowTracker.markDirty(n.y);
    for (let _ = 0; _ < r; ++_) {
      let E = n.lines.get(n.y + n.ybase);
      for (let B = 0; B < A && !(d + B >= a); ++B) this._writeToCell(E, d + B, o, _ * A + B), m++;
      if (t.scrolling) _ < r - 1 && this._terminal._core._inputHandler.lineFeed();
      else if (++n.y >= l) break;
      n.x = d;
    }
    this._terminal._core._inputHandler._dirtyRowTracker.markDirty(n.y), t.scrolling ? t.cursorPos === "iip" ? n.x = Math.min(d + A, a) : n.x = d : (n.x = h, n.y = g);
    let I = [];
    for (let [_, E] of this._images.entries()) E.tileCount < 1 && ((_a = E.marker) == null ? void 0 : _a.dispose(), I.push(_));
    for (let _ of I) this._delImg(_);
    let C = this._terminal.registerMarker(0);
    C == null ? void 0 : C.onDispose(() => {
      this._images.get(o) && this._delImg(o);
    }), this._terminal.buffer.active.type === "alternate" && this._evictOnAlternate();
    let p = { orig: e, origCellSize: i, actual: e, actualCellSize: { ...i }, marker: C || void 0, tileCount: m, bufferType: this._terminal.buffer.active.type, layer: t.layer, zIndex: t.zIndex };
    return this._images.set(o, p), (_b = this.onImageAdded) == null ? void 0 : _b.call(this), o;
  }
  render(e) {
    var _a, _b;
    let t = false, i = false;
    for (let h of this._images.values()) if (h.layer === "bottom" ? i = true : t = true, t && i) break;
    if (t && !this._renderer.hasLayer("top") && (this._renderer.insertLayerToDom("top"), !this._renderer.hasLayer("top"))) return;
    if (i && !this._renderer.hasLayer("bottom") && this._renderer.insertLayerToDom("bottom"), this._renderer.rescaleCanvas(), !this._images.size) {
      this._fullyCleared || (this._renderer.clearAll(), this._fullyCleared = true, this._needsFullClear = false), this._renderer.hasLayer("top") && this._renderer.removeLayerFromDom("top"), this._renderer.hasLayer("bottom") && this._renderer.removeLayerFromDom("bottom");
      return;
    }
    !t && this._renderer.hasLayer("top") && (this._renderer.clearAll("top"), this._renderer.removeLayerFromDom("top")), !i && this._renderer.hasLayer("bottom") && (this._renderer.clearAll("bottom"), this._renderer.removeLayerFromDom("bottom")), this._needsFullClear && (this._renderer.clearAll(), this._fullyCleared = true, this._needsFullClear = false);
    let { start: A, end: r } = e, o = this._terminal._core.buffer, n = this._terminal._core.cols;
    this._renderer.clearLines(A, r);
    let a = [], l = [];
    for (let h = A; h <= r; ++h) {
      let g = o.lines.get(h + o.ydisp);
      if (!g) return;
      for (let d = 0; d < n; ++d) {
        let m = (_a = g.getExtended(d)) == null ? void 0 : _a.payload;
        if (m instanceof w) {
          let I = m.imageId;
          if (I === void 0 || I === -1) continue;
          let C = this._images.get(I);
          if (m.tileId !== -1) {
            let p = m.tileId, _ = d, E = 1;
            for (; ++d < n; ) {
              let B = (_b = g.getExtended(d)) == null ? void 0 : _b.payload;
              if (!(B instanceof w) || B.imageId !== I || B.tileId !== p + E) break;
              E++;
            }
            d--, C ? C.actual && a.push({ imgSpec: C, tileId: p, col: _, row: h, count: E }) : this._opts.showPlaceholder && l.push({ col: _, row: h, count: E }), this._fullyCleared = false;
          }
        }
      }
    }
    a.sort((h, g) => h.imgSpec.zIndex - g.imgSpec.zIndex);
    for (let h of l) this._renderer.drawPlaceholder(h.col, h.row, h.count);
    for (let h of a) this._renderer.draw(h.imgSpec, h.tileId, h.col, h.row, h.count);
  }
  viewportResize(e) {
    var _a, _b;
    if (!this._images.size) {
      this._viewportMetrics = e;
      return;
    }
    if (this._viewportMetrics.cols >= e.cols) {
      this._viewportMetrics = e;
      return;
    }
    let t = this._terminal._core.buffer, i = t.lines.length, A = this._viewportMetrics.cols - 1;
    for (let r = 0; r < i; ++r) {
      let o = t.lines.get(r), n = (_a = o.getExtended(A)) == null ? void 0 : _a.payload;
      if (n instanceof w) {
        let a = n.imageId;
        if (a === void 0 || a === -1) continue;
        let l = this._images.get(a);
        if (!l) continue;
        let h = Math.ceil((((_b = l.actual) == null ? void 0 : _b.width) || 0) / l.actualCellSize.width);
        if (n.tileId % h + 1 >= h) continue;
        let g = false;
        for (let I = A + 1; I > e.cols; ++I) if (o.hasContent(I)) {
          g = true;
          break;
        }
        if (g) continue;
        let d = Math.min(e.cols, h - n.tileId % h + A), m = n.tileId;
        for (let I = A + 1; I < d; ++I) this._writeToCell(o, I, a, ++m), l.tileCount++;
      }
    }
    this._viewportMetrics = e;
  }
  getImageAtBufferCell(e, t) {
    var _a, _b, _c;
    let A = this._terminal._core.buffer.lines.get(t);
    if (A) {
      let r = (_a = A.getExtended(e)) == null ? void 0 : _a.payload;
      if (r instanceof w && r.imageId && r.imageId !== -1) {
        let o = (_b = this._images.get(r.imageId)) == null ? void 0 : _b.orig;
        if (window.ImageBitmap && o instanceof ImageBitmap) {
          let n = D.createCanvas(window.document, o.width, o.height);
          return (_c = n.getContext("2d")) == null ? void 0 : _c.drawImage(o, 0, 0, o.width, o.height), n;
        }
        return o;
      }
    }
  }
  extractTileAtBufferCell(e, t) {
    var _a;
    let A = this._terminal._core.buffer.lines.get(t);
    if (A) {
      let r = (_a = A.getExtended(e)) == null ? void 0 : _a.payload;
      if (r instanceof w && r.imageId && r.imageId !== -1 && r.tileId !== -1) {
        let o = this._images.get(r.imageId);
        if (o) return this._renderer.extractTile(o, r.tileId);
      }
    }
  }
  _evictOldest(e) {
    var _a;
    let t = this._getStoredPixels(), i = t;
    for (; this._pixelLimit < i + e && this._images.size; ) {
      let A = this._images.get(++this._lowestId);
      A && A.orig && (i -= A.orig.width * A.orig.height, A.actual && A.orig !== A.actual && (i -= A.actual.width * A.actual.height), (_a = A.marker) == null ? void 0 : _a.dispose(), this._delImg(this._lowestId));
    }
    return t - i;
  }
  _writeToCell(e, t, i, A) {
    let r = this._workCell;
    if (e.loadCell(t, r), this._workCell.hasExtendedAttrs()) {
      let n = r.extended.payload;
      if (n instanceof w) {
        let a = this._images.get(n.imageId);
        a && a.tileCount--, n.imageId = i, n.tileId = A;
        return;
      }
    }
    let o = r.extended.clone();
    o.payload = new w(i, A), r.extended = o, r.updateExtended(), e.setCell(t, r);
  }
  _evictOnAlternate() {
    var _a, _b;
    for (let i of this._images.values()) i.bufferType === "alternate" && (i.tileCount = 0);
    let e = this._terminal._core.buffer;
    for (let i = 0; i < this._terminal.rows; ++i) {
      let A = e.lines.get(i);
      if (A) for (let r = 0; r < this._terminal.cols; ++r) {
        let o = (_a = A.getExtended(r)) == null ? void 0 : _a.payload;
        if (o instanceof w) {
          let n = this._images.get(o.imageId);
          n && n.tileCount++;
        }
      }
    }
    let t = [];
    for (let [i, A] of this._images.entries()) A.bufferType === "alternate" && !A.tileCount && ((_b = A.marker) == null ? void 0 : _b.dispose(), t.push(i));
    for (let i of t) this._delImg(i);
  }
};
var Ye = R(fe());
var qe = R(Ge());
function ee(s5) {
  let e = "";
  for (let t = 0; t < s5.length; ++t) e += String.fromCharCode(s5[t]);
  return e;
}
function De(s5) {
  let e = 0;
  for (let t = 0; t < s5.length; ++t) {
    if (s5[t] < 48 || s5[t] > 57) throw new Error("illegal char");
    e = e * 10 + s5[t] - 48;
  }
  return e;
}
function Ue(s5) {
  let e = ee(s5);
  if (!e.match(/^((auto)|(\d+?((px)|(%)){0,1}))$/)) throw new Error("illegal size");
  return e;
}
function wt(s5) {
  if (typeof Buffer < "u") return Buffer.from(ee(s5), "base64").toString();
  let e = atob(ee(s5)), t = new Uint8Array(e.length);
  for (let i = 0; i < t.length; ++i) t[i] = e.charCodeAt(i);
  return new TextDecoder().decode(t);
}
var Oe = { inline: De, size: De, name: wt, width: Ue, height: Ue, preserveAspectRatio: De };
var Je = [70, 105, 108, 101];
var Ke = [77, 117, 108, 116, 105, 112, 97, 114, 116, 70, 105, 108, 101];
var be = [70, 105, 108, 101, 80, 97, 114, 116];
var we = [70, 105, 108, 101, 69, 110, 100];
var ye = [82, 101, 112, 111, 114, 116, 67, 101, 108, 108, 83, 105, 122, 101];
var xe = 1024;
var te = class {
  constructor() {
    this.state = 0;
    this._buffer = new Uint32Array(xe);
    this._position = 0;
    this._key = "";
    this.fields = {};
  }
  reset() {
    this._buffer.fill(0), this.state = 0, this._position = 0, this.fields = {}, this._key = "";
  }
  end() {
    if (this.state === 0) {
      if (this._position === we.length) {
        for (let e = 0; e < we.length; ++e) if (this._buffer[e] !== we[e]) return this._a();
        return this.fields.type = 4, this.state = 4, 0;
      }
      if (this._position === ye.length) {
        for (let e = 0; e < ye.length; ++e) if (this._buffer[e] !== ye[e]) return this._a();
        return this.fields.type = 5, this.state = 4, 0;
      }
      return this._a();
    }
    return this.state === 4 ? 0 : this.state === 3 && this.fields.type === 2 ? this._storeValue(this._position) ? (this.state = 4, 0) : this._a() : this._a();
  }
  parse(e, t, i) {
    let A = this.state, r = this._position, o = this._buffer;
    if (A === 1 || A === 4 || A === 0 && r > 14) return -1;
    for (let n = t; n < i; ++n) {
      let a = e[n];
      switch (a) {
        case 59:
          if (!this._storeValue(r)) return this._a();
          A = 2, r = 0;
          break;
        case 61:
          if (A === 0) {
            if (o[0] === 70) {
              let l = 0;
              for (; l < Je.length; ++l) if (o[l] !== Je[l]) return this._a();
              if (this.fields.type = 1, r === be.length) {
                for (; l < be.length; ++l) if (o[l] !== be[l]) return this._a();
                return this.fields.type = 3, this.state = 4, n + 1;
              }
            } else if (o[0] === 77) {
              for (let l = 0; l < Ke.length; ++l) if (o[l] !== Ke[l]) return this._a();
              this.fields.type = 2;
            } else return this._a();
            A = 2, r = 0;
          } else if (A === 2) {
            if (!this._storeKey(r)) return this._a();
            A = 3, r = 0;
          } else if (A === 3) {
            if (r >= xe) return this._a();
            o[r++] = a;
          }
          break;
        case 58:
          return A === 3 && !this._storeValue(r) ? this._a() : (this.state = 4, n + 1);
        default:
          if (r >= xe) return this._a();
          o[r++] = a;
      }
    }
    return this.state = A, this._position = r, -2;
  }
  _a() {
    return this.fields.type = 0, this.state = 1, -1;
  }
  _storeKey(e) {
    let t = ee(this._buffer.subarray(0, e));
    return t ? (this._key = t, this.fields[t] = null, true) : false;
  }
  _storeValue(e) {
    if (this._key) {
      try {
        let t = this._buffer.slice(0, e);
        this.fields[this._key] = Oe[this._key] ? Oe[this._key](t) : t;
      } catch {
        return false;
      }
      return true;
    }
    return false;
  }
};
var M = { mime: "unsupported", width: 0, height: 0 };
function Pe(s5) {
  if (s5.length < 32) return M;
  let e = new Uint32Array(s5.buffer, s5.byteOffset, 8);
  if (e[0] === 1196314761 && e[1] === 169478669 && e[3] === 1380206665) return { mime: "image/png", width: s5[16] << 24 | s5[17] << 16 | s5[18] << 8 | s5[19], height: s5[20] << 24 | s5[21] << 16 | s5[22] << 8 | s5[23] };
  if (s5[0] === 255 && s5[1] === 216 && s5[2] === 255) {
    let [t, i] = yt(s5);
    return { mime: "image/jpeg", width: t, height: i };
  }
  if (e[0] === 944130375 && (s5[4] === 55 || s5[4] === 57) && s5[5] === 97) return { mime: "image/gif", width: s5[7] << 8 | s5[6], height: s5[9] << 8 | s5[8] };
  if (e[0] === 1718185841) return { mime: "image/qoi", width: s5[4] << 24 | s5[5] << 16 | s5[6] << 8 | s5[7], height: s5[8] << 24 | s5[9] << 16 | s5[10] << 8 | s5[11] };
  if (e[0] === 1179011410 && e[2] === 1346520407 && (e[3] & 16777215) === 3690582) {
    switch (s5[15]) {
      case 88:
        return { mime: "image/webp", width: (s5[24] | s5[25] << 8 | s5[26] << 16) + 1, height: (s5[27] | s5[28] << 8 | s5[29] << 16) + 1 };
      case 76:
        if (s5[20] !== 47) return M;
        let t = s5[21] | s5[22] << 8 | s5[23] << 16 | s5[24] << 24;
        return { mime: "image/webp", width: (t & 16383) + 1, height: (t >>> 14 & 16383) + 1 };
      case 32:
        return s5[23] !== 157 || s5[24] !== 1 || s5[25] !== 42 ? M : { mime: "image/webp", width: (s5[26] | s5[27] << 8) & 16383, height: (s5[28] | s5[29] << 8) & 16383 };
    }
    return M;
  }
  if (e[1] === 1887007846 && (e[2] === 1718187617 || e[2] === 1936291425)) {
    let t = -1, i = Math.min(s5.length - 16, 1024);
    for (let A = 8; A < i; A++) if (s5[A] === 105 && s5[A + 1] === 115 && s5[A + 2] === 112 && s5[A + 3] === 101) {
      t = A;
      break;
    }
    if (t !== -1) {
      let A = s5[t + 8] << 24 | s5[t + 9] << 16 | s5[t + 10] << 8 | s5[t + 11], r = s5[t + 12] << 24 | s5[t + 13] << 16 | s5[t + 14] << 8 | s5[t + 15];
      if (A > 0 && r > 0) return { mime: "image/avif", width: A, height: r };
    }
    return M;
  }
  return M;
}
function yt(s5) {
  let e = s5.length, t = 4, i = s5[t] << 8 | s5[t + 1];
  for (; ; ) {
    if (t += i, t >= e) return [0, 0];
    if (s5[t] !== 255) return [0, 0];
    if (s5[t + 1] === 192 || s5[t + 1] === 194) return t + 8 < e ? [s5[t + 7] << 8 | s5[t + 8], s5[t + 5] << 8 | s5[t + 6]] : [0, 0];
    t += 2, i = s5[t] << 8 | s5[t + 1];
  }
}
var Se = { type: 0, name: "Unnamed file", size: 0, width: "auto", height: "auto", preserveAspectRatio: 1, inline: 0 };
var ie = class {
  constructor(e, t, i, A) {
    this._opts = e;
    this._renderer = t;
    this._storage = i;
    this._coreTerminal = A;
    this._aborted = false;
    this._hp = new te();
    this._header = Se;
    this._isMultipart = false;
    this._abortMulti = false;
    let r = Math.ceil(this._opts.iipSizeLimit * 4 / 3), o = Math.min(1048576, r);
    this._dec = new Ye.default(4194304, r, o), this._qoiDec = new qe.default(4194304);
  }
  reset() {
    this._hp.reset(), this._dec.release(), this._qoiDec.release();
  }
  start() {
    this._aborted = false, this._hp.reset();
  }
  put(e, t, i) {
    if (!this._aborted) if (this._hp.state === 4) this._dec.put(e.subarray(t, i)) !== 0 && (this._dec.release(), this._aborted = true);
    else {
      let A = this._hp.parse(e, t, i);
      if (A === -1) {
        this._aborted = true;
        return;
      }
      if (A > 0) {
        if (this._hp.fields.type === 1) {
          if (this._isMultipart && (this._isMultipart = false, this._abortMulti = false, this._dec.release()), this._header = Object.assign({}, Se, this._hp.fields), !this._header.inline) {
            this._aborted = true;
            return;
          }
          this._dec.init();
        } else if (this._abortMulti) {
          this._aborted = true;
          return;
        }
        this._dec.put(e.subarray(A, i)) !== 0 && (this._dec.release(), this._aborted = true, this._isMultipart && (this._abortMulti = true));
      }
    }
  }
  end(e) {
    var _a, _b;
    if (this._aborted || this._hp.state !== 4 && this._hp.end()) return true;
    let t = this._hp.fields.type;
    if (t === 3) return true;
    if (t === 5) {
      let a = b.width, l = b.height;
      this._renderer.dimensions && (a = this._renderer.dimensions.css.canvas.width / this._coreTerminal.cols, l = this._renderer.dimensions.css.canvas.height / this._coreTerminal.rows);
      let h = ((_a = this._coreTerminal._core._coreBrowserService) == null ? void 0 : _a.dpr) ?? 1, g = `\x1B]1337;ReportCellSize=${l.toFixed(3)};${a.toFixed(3)};${h.toFixed(3)}\x1B\\`;
      return this._coreTerminal.input(g, false), true;
    }
    if (t === 2) return this._header = Object.assign({}, Se, this._hp.fields), this._isMultipart = true, this._abortMulti = false, this._dec.release(), this._dec.init(), true;
    if (t === 4 && (!this._isMultipart || (this._isMultipart = false, this._abortMulti || this._header.type !== 2))) return true;
    let i = 0, A = 0, r, o = M;
    if ((r = e) && ((r = !this._dec.end()) ? (o = Pe(this._dec.data8), (r = o.mime !== "unsupported") ? (i = o.width, A = o.height, (r = i && A && i * A < this._opts.pixelLimit) ? ([i, A] = this._resize(i, A).map(Math.floor), r = i && A && i * A < this._opts.pixelLimit) : console.warn(`IIP: image dimension issue ${o.width}x${o.height}`)) : console.warn("IIP: unsupported image type")) : console.warn("IIP: error during BASE64 decoding")), !r) return this._dec.release(), true;
    let n;
    if (o.mime === "image/qoi") {
      let a = this._qoiDec.decode(this._dec.data8);
      if (n = new ImageData(new Uint8ClampedArray(a.buffer, a.byteOffset, a.byteLength), this._qoiDec.width, this._qoiDec.height), this._qoiDec.release(), i === this._qoiDec.width && A === this._qoiDec.height) {
        this._dec.release();
        let l = D.createCanvas(void 0, this._qoiDec.width, this._qoiDec.height);
        return (_b = l.getContext("2d")) == null ? void 0 : _b.putImageData(n, 0, 0), this._storage.addImage(l), true;
      }
    } else n = new Blob([this._dec.data8], { type: o.mime });
    return this._dec.release(), createImageBitmap(n, { resizeWidth: i, resizeHeight: A }).then((a) => (this._storage.addImage(a), true)).catch((a) => (console.warn(`IIP: decoding error ${o.mime} ${o.width}x${o.height}`, a), true));
  }
  _resize(e, t) {
    var _a, _b, _c, _d;
    let i = ((_a = this._renderer.dimensions) == null ? void 0 : _a.css.cell.width) || b.width, A = ((_b = this._renderer.dimensions) == null ? void 0 : _b.css.cell.height) || b.height, r = ((_c = this._renderer.dimensions) == null ? void 0 : _c.css.canvas.width) || i * this._coreTerminal.cols, o = ((_d = this._renderer.dimensions) == null ? void 0 : _d.css.canvas.height) || A * this._coreTerminal.rows, n = this._dim(this._header.width, r, i), a = this._dim(this._header.height, o, A);
    if (!n && !a) {
      let l = r / e, h = (o - A) / t, g = Math.min(l, h);
      return g < 1 ? [e * g, t * g] : [e, t];
    }
    return n ? this._header.preserveAspectRatio || !n || !a ? [n, t * n / e] : [n, a] : [e * a / t, a];
  }
  _dim(e, t, i) {
    return e === "auto" ? 0 : e.endsWith("%") ? parseInt(e.slice(0, -1), 10) * t / 100 : e.endsWith("px") ? parseInt(e.slice(0, -2), 10) : parseInt(e, 10) * i;
  }
};
var ze = R(fe());
function Me(s5) {
  let e = {}, t = s5.split(",");
  for (let i of t) {
    let A = i.indexOf("=");
    if (A === -1) continue;
    let r = i.substring(0, A), o = i.substring(A + 1);
    if (r === "a") {
      e.action = o;
      continue;
    }
    if (r === "o") {
      e.compression = o;
      continue;
    }
    if (r === "t") {
      e.transmission = o;
      continue;
    }
    if (r === "d") {
      e.deleteSelector = o;
      continue;
    }
    let n = parseInt(o, 10);
    switch (r) {
      case "f":
        e.format = n;
        break;
      case "i":
        e.id = n;
        break;
      case "I":
        e.imageNumber = n;
        break;
      case "s":
        e.width = n;
        break;
      case "v":
        e.height = n;
        break;
      case "x":
        e.x = n;
        break;
      case "y":
        e.y = n;
        break;
      case "w":
        e.sourceWidth = n;
        break;
      case "h":
        e.sourceHeight = n;
        break;
      case "X":
        e.xOffset = n;
        break;
      case "Y":
        e.yOffset = n;
        break;
      case "c":
        e.columns = n;
        break;
      case "r":
        e.rows = n;
        break;
      case "m":
        e.more = n;
        break;
      case "q":
        e.quiet = n;
        break;
      case "C":
        e.cursorMovement = n;
        break;
      case "z":
        e.zIndex = n;
        break;
      case "p":
        e.placementId = n;
        break;
    }
  }
  return e;
}
var We = 0;
var Ae = class {
  constructor(e, t, i, A) {
    this._opts = e;
    this._renderer = t;
    this._kittyStorage = i;
    this._coreTerminal = A;
    this._aborted = false;
    this._decodeError = false;
    this._activeDecoder = null;
    this._inControlData = true;
    this._controlData = new Uint32Array(512);
    this._controlLength = 0;
    this._encodedSizeLimit = 0;
    this._totalEncodedSize = 0;
    this._parsedCommand = null;
    this._pendingTransmissions = /* @__PURE__ */ new Map();
    this._maxEncodedBytes = Math.ceil(this._opts.kittySizeLimit * 4 / 3), this._initialEncodedBytes = Math.min(4194304, this._maxEncodedBytes);
  }
  reset() {
    this._cleanupAllPending(), this._activeDecoder && (this._activeDecoder.release(), this._activeDecoder = null), this._kittyStorage.reset();
  }
  dispose() {
    this.reset();
  }
  _removePendingEntry(e) {
    this._pendingTransmissions.delete(e), this._lastPendingKey === e && (this._lastPendingKey = void 0);
  }
  _cleanupAllPending() {
    for (let e of this._pendingTransmissions.values()) e.decoder.release();
    this._pendingTransmissions.clear(), this._lastPendingKey = void 0;
  }
  start() {
    this._aborted = false, this._decodeError = false, this._inControlData = true, this._controlLength = 0, this._parsedCommand = null, this._encodedSizeLimit = this._maxEncodedBytes, this._totalEncodedSize = 0, this._activeDecoder = null;
  }
  put(e, t, i) {
    if (!this._aborted) if (!this._inControlData) this._streamPayload(e, t, i);
    else {
      let A = i;
      for (let o = t; o < i; o++) if (e[o] === 59) {
        this._inControlData = false, A = o;
        break;
      }
      let r = A - t;
      if (this._controlLength + r > 512) {
        this._aborted = true;
        return;
      }
      if (this._controlData.set(e.subarray(t, A), this._controlLength), this._controlLength += r, !this._inControlData) {
        if (this._parsedCommand = Me(this._parseControlDataString()), this._parsedCommand.id !== void 0 && this._parsedCommand.imageNumber !== void 0) {
          this._sendResponse(this._parsedCommand.id, "EINVAL:cannot specify both i and I keys", this._parsedCommand.quiet ?? 0), this._aborted = true;
          return;
        }
        if (this._parsedCommand.action === "d") return;
        let o = A + 1;
        o < i && this._streamPayload(e, o, i);
      }
    }
  }
  _streamPayload(e, t, i) {
    var _a;
    if (this._aborted) return;
    let A = ((_a = this._parsedCommand) == null ? void 0 : _a.id) ?? this._lastPendingKey ?? 0, r = this._pendingTransmissions.get(A), o = (r == null ? void 0 : r.totalEncodedSize) ?? 0;
    if (this._totalEncodedSize += i - t, o + this._totalEncodedSize > this._encodedSizeLimit) {
      let a = this._activeDecoder ?? (r == null ? void 0 : r.decoder);
      a && a.release(), this._activeDecoder = null, r && this._removePendingEntry(A), this._aborted = true;
      return;
    }
    this._decodeError || ((r == null ? void 0 : r.decoder) && !this._activeDecoder && (this._activeDecoder = r.decoder), this._activeDecoder || (this._activeDecoder = new ze.default(4194304, this._maxEncodedBytes, this._initialEncodedBytes), this._activeDecoder.init()), this._activeDecoder.put(e.subarray(t, i)) !== We && (this._activeDecoder.release(), this._activeDecoder = null, this._decodeError = true, r && this._removePendingEntry(A)));
  }
  end(e) {
    if (this._aborted || !e) return this._activeDecoder && (this._activeDecoder.release(), this._activeDecoder = null), true;
    if (this._inControlData) return this._handleNoPayloadCommand();
    let t = this._parsedCommand;
    if (t.action === "d") return this._handleDelete(t);
    let i = t.id ?? this._lastPendingKey ?? 0, A = t.more === 1, r = this._pendingTransmissions.get(i);
    if (A) return this._activeDecoder && (r ? (r.totalEncodedSize += this._totalEncodedSize, r.decodeError = r.decodeError || this._decodeError) : this._pendingTransmissions.set(i, { cmd: { ...t }, decoder: this._activeDecoder, totalEncodedSize: this._totalEncodedSize, decodeError: this._decodeError }), this._lastPendingKey = i, this._activeDecoder = null), true;
    r && (this._lastPendingKey = void 0);
    let o = this._decodeError, n = t, a = this._activeDecoder;
    r && (n = r.cmd, a = r.decoder, o = o || r.decodeError, this._pendingTransmissions.delete(i));
    let l = new Uint8Array(0);
    a && (a.end() !== We && (o = true), l = a.data8), this._activeDecoder = null;
    let h = this._handleCommandWithBytesAndCmd(n, l, o);
    return a && a.release(), h;
  }
  _parseControlDataString() {
    let e = "";
    for (let t = 0; t < this._controlLength; t++) e += String.fromCodePoint(this._controlData[t]);
    return e;
  }
  _handleNoPayloadCommand() {
    let e = Me(this._parseControlDataString());
    if (e.id !== void 0 && e.imageNumber !== void 0) return this._sendResponse(e.id, "EINVAL:cannot specify both i and I keys", e.quiet ?? 0), true;
    switch (e.action ?? "t") {
      case "d":
        return this._handleDelete(e);
      case "q":
        return this._sendResponse(e.id ?? 0, "OK", e.quiet ?? 0), true;
      case "p":
        return this._handlePlacement(e);
      default:
        return e.id !== void 0 && this._sendResponse(e.id, "EINVAL:unsupported action", e.quiet ?? 0), true;
    }
  }
  _handleCommandWithBytesAndCmd(e, t, i) {
    switch (e.action ?? "t") {
      case "t": {
        let r = this._handleTransmit(e, t, i);
        return (e.transmission ?? "d") === "d" && e.id !== void 0 && (i ? this._sendResponse(e.id, "EINVAL:invalid base64 data", e.quiet ?? 0) : t.length > 0 && this._sendResponse(e.id, "OK", e.quiet ?? 0)), r;
      }
      case "T":
        return this._handleTransmitDisplay(e, t, i);
      case "q":
        return this._handleQuery(e, t, i);
      case "p":
        return this._handlePlacement(e);
      default:
        return e.id !== void 0 && this._sendResponse(e.id, "EINVAL:unsupported action", e.quiet ?? 0), true;
    }
  }
  _handlePlacement(e) {
    if (e.id === void 0) return true;
    let t = e.id, i = this._kittyStorage.getImage(t);
    return i ? this._displayImage(i, e).then((r) => (this._sendResponse(t, r ? "OK" : "EINVAL:image rendering failed", e.quiet ?? 0, e.placementId), true)) : (this._sendResponse(t, "ENOENT:image not found", e.quiet ?? 0, e.placementId), true);
  }
  _handleTransmit(e, t, i) {
    return (e.transmission ?? "d") !== "d" ? (e.id !== void 0 && this._sendResponse(e.id, "EINVAL:unsupported transmission medium", e.quiet ?? 0), true) : (i || t.length === 0 || this._kittyStorage.storeImage(e.id, { data: new Blob([t]), width: e.width ?? 0, height: e.height ?? 0, format: e.format ?? 32, compression: e.compression ?? "" }), true);
  }
  _handleTransmitDisplay(e, t, i) {
    if (i) return e.id !== void 0 && this._sendResponse(e.id, "EINVAL:invalid base64 data", e.quiet ?? 0), true;
    this._handleTransmit(e, t, i);
    let A = e.id ?? this._kittyStorage.lastImageId, r = this._kittyStorage.getImage(A);
    if (r) {
      let o = this._displayImage(r, e);
      return e.id !== void 0 ? o.then((n) => (this._sendResponse(A, n ? "OK" : "EINVAL:image rendering failed", e.quiet ?? 0), true)) : o.then(() => true);
    }
    return true;
  }
  _handleQuery(e, t, i) {
    let A = e.id ?? 0, r = e.quiet ?? 0;
    if ((e.transmission ?? "d") !== "d") return this._sendResponse(A, "EINVAL:unsupported transmission medium", r), true;
    if (i) return this._sendResponse(A, "EINVAL:invalid base64 data", r), true;
    if (t.length === 0) return this._sendResponse(A, "OK", r), true;
    let n = e.format ?? 32;
    if (n === 100) this._sendResponse(A, "OK", r);
    else {
      let a = e.width ?? 0, l = e.height ?? 0;
      if (!a || !l) return this._sendResponse(A, "EINVAL:width and height required for raw pixel data", r), true;
      let h = n === 32 ? 4 : 3, g = a * l * h;
      if (t.length < g) return this._sendResponse(A, "EINVAL:insufficient pixel data", r), true;
      this._sendResponse(A, "OK", r);
    }
    return true;
  }
  _handleDelete(e) {
    switch (e.deleteSelector ?? "a") {
      case "a":
      case "A":
        this._cleanupAllPending(), this._kittyStorage.deleteAll();
        break;
      case "i":
      case "I":
        if (e.id !== void 0) {
          let i = this._pendingTransmissions.get(e.id);
          i && i.decoder.release(), this._removePendingEntry(e.id), this._kittyStorage.deleteById(e.id);
        }
        break;
      default:
        break;
    }
    return true;
  }
  _sendResponse(e, t, i, A) {
    let r = t === "OK";
    if (r && i >= 1 || !r && i >= 2) return;
    let o = A ? `,p=${A}` : "", n = `\x1B_Gi=${e}${o};${t}\x1B\\`;
    this._coreTerminal._core.coreService.triggerDataEvent(n);
  }
  _displayImage(e, t) {
    return this._decodeAndDisplay(e, t).then(() => true).catch(() => false);
  }
  async _decodeAndDisplay(e, t) {
    var _a, _b;
    let i = await this._createBitmap(e);
    try {
      let A = Math.max(0, t.x ?? 0), r = Math.max(0, t.y ?? 0), o = t.sourceWidth || i.width - A, n = t.sourceHeight || i.height - r, a = Math.max(0, i.width - A), l = Math.max(0, i.height - r), h = Math.max(0, Math.min(o, a)), g = Math.max(0, Math.min(n, l));
      if (h === 0 || g === 0) throw new Error("invalid source rectangle");
      if (A !== 0 || r !== 0 || h !== i.width || g !== i.height) {
        let T = await createImageBitmap(i, A, r, h, g);
        i.close(), i = T;
      }
      let d = ((_a = this._renderer.dimensions) == null ? void 0 : _a.css.cell.width) || b.width, m = ((_b = this._renderer.dimensions) == null ? void 0 : _b.css.cell.height) || b.height, I, C;
      t.columns !== void 0 && t.rows !== void 0 ? (I = t.columns, C = t.rows) : t.columns !== void 0 ? (I = t.columns, C = Math.max(1, Math.ceil(i.height / i.width * (I * d) / m))) : t.rows !== void 0 ? (C = t.rows, I = Math.max(1, Math.ceil(i.width / i.height * (C * m) / d))) : (I = Math.ceil(i.width / d), C = Math.ceil(i.height / m));
      let p = i.width, _ = i.height;
      if ((t.columns !== void 0 || t.rows !== void 0) && (p = Math.round(I * d), _ = Math.round(C * m)), p * _ > this._opts.pixelLimit) throw new Error("image exceeds pixel limit");
      let E = this._coreTerminal._core.buffer, B = E.x, Y = E.y, q = E.ybase, At = t.zIndex !== void 0 && t.zIndex < 0 ? "bottom" : "top";
      if (p !== i.width || _ !== i.height) {
        let T = await createImageBitmap(i, { resizeWidth: p, resizeHeight: _ });
        i.close(), i = T;
      }
      let ge = Math.min(Math.max(0, t.xOffset ?? 0), d - 1), de = Math.min(Math.max(0, t.yOffset ?? 0), m - 1);
      if (ge !== 0 || de !== 0) {
        let T = t.columns !== void 0 ? Math.round(I * d) : i.width + ge, rt = t.rows !== void 0 ? Math.round(C * m) : i.height + de, W = D.createCanvas(window.document, T, rt), Re = W.getContext("2d");
        if (!Re) throw new Error("Failed to create offset canvas context");
        Re.drawImage(i, ge, de);
        let nt = await createImageBitmap(W);
        if (W.width = W.height = 0, i.close(), i = nt, p = i.width, _ = i.height, p * _ > this._opts.pixelLimit) throw new Error("image exceeds pixel limit");
        t.columns === void 0 && (I = Math.ceil(i.width / d)), t.rows === void 0 && (C = Math.ceil(i.height / m));
      }
      let st = t.zIndex ?? 0;
      if (this._kittyStorage.addImage(e.id, i, true, At, st), i = void 0, t.cursorMovement === 1) {
        let T = E.ybase - q;
        E.x = B, E.y = Math.max(Y - T, 0);
      } else E.x = Math.min(B + I, this._coreTerminal.cols);
    } catch (A) {
      throw i == null ? void 0 : i.close(), A;
    }
  }
  async _createBitmap(e) {
    let t = new Uint8Array(await e.data.arrayBuffer());
    if (e.compression === "z" && (t = await this._decompressZlib(t)), e.format === 100) {
      let p = new Blob([t], { type: "image/png" });
      if (!window.createImageBitmap) {
        let _ = URL.createObjectURL(p), E = new Image();
        return new Promise((B, Y) => {
          E.addEventListener("load", () => {
            var _a;
            URL.revokeObjectURL(_);
            let q = D.createCanvas(window.document, E.width, E.height);
            (_a = q.getContext("2d")) == null ? void 0 : _a.drawImage(E, 0, 0), createImageBitmap(q).then(B).catch(Y);
          }), E.addEventListener("error", () => {
            URL.revokeObjectURL(_), Y(new Error("Failed to load image"));
          }), E.src = _;
        });
      }
      return createImageBitmap(p);
    }
    let i = e.width, A = e.height;
    if (!i || !A) throw new Error("Width and height required for raw pixel data");
    let r = e.format === 32 ? 4 : 3, o = i * A * r;
    if (t.length < o) throw new Error("Insufficient pixel data");
    let n = i * A;
    if (e.format === 32) return createImageBitmap(new ImageData(new Uint8ClampedArray(t.buffer, t.byteOffset, n * 4), i, A));
    let a = new Uint8ClampedArray(n * 4), l = new Uint32Array(t.buffer, t.byteOffset, Math.floor(t.byteLength / 4)), h = new Uint32Array(a.buffer), g = n & -4, d = 0, m = 0;
    for (let p = 0; p < g; p += 4) {
      let _ = l[d++], E = l[d++], B = l[d++];
      h[m++] = 4278190080 | _, h[m++] = 4278190080 | _ >>> 24 | E << 8, h[m++] = 4278190080 | E >>> 16 | B << 16, h[m++] = 4278190080 | B >>> 8;
    }
    let I = g * 3, C = g * 4;
    for (let p = g; p < n; p++) a[C] = t[I], a[C + 1] = t[I + 1], a[C + 2] = t[I + 2], a[C + 3] = 255, I += 3, C += 4;
    return createImageBitmap(new ImageData(a, i, A));
  }
  async _decompressZlib(e) {
    try {
      return await this._decompress(e, "deflate");
    } catch {
      return await this._decompress(e, "deflate-raw");
    }
  }
  async _decompress(e, t) {
    let i = new DecompressionStream(t), A = i.writable.getWriter();
    A.write(e), A.close();
    let r = [], o = i.readable.getReader();
    for (; ; ) {
      let { done: h, value: g } = await o.read();
      if (h) break;
      r.push(g);
    }
    let n = r.reduce((h, g) => h + g.length, 0), a = new Uint8Array(n), l = 0;
    for (let h of r) a.set(h, l), l += h.length;
    return a;
  }
  get images() {
    return this._kittyStorage.images;
  }
  get _kittyIdToStorageId() {
    return this._kittyStorage.kittyIdToStorageId;
  }
  get pendingTransmissions() {
    return this._pendingTransmissions;
  }
};
var O = class O2 {
  constructor(e) {
    this._storage = e;
    this._nextImageId = 1;
    this._images = /* @__PURE__ */ new Map();
    this._kittyIdToStorageId = /* @__PURE__ */ new Map();
    this._storageIdToKittyId = /* @__PURE__ */ new Map();
    this._handleStorageImageDeleted = (e2) => {
      let t = this._storageIdToKittyId.get(e2);
      t !== void 0 && (this._kittyIdToStorageId.delete(t), this._storageIdToKittyId.delete(e2), this._images.delete(t));
    };
    this._addImageOpts = { scrolling: true, layer: "top", zIndex: 0, cursorPos: "iip" };
    this._previousOnImageDeleted = this._storage.onImageDeleted, this._wrappedOnImageDeleted = (t) => {
      var _a;
      (_a = this._previousOnImageDeleted) == null ? void 0 : _a.call(this, t), this._handleStorageImageDeleted(t);
    }, this._storage.onImageDeleted = this._wrappedOnImageDeleted;
  }
  reset() {
    this._nextImageId = 1, this._images.clear(), this._kittyIdToStorageId.clear(), this._storageIdToKittyId.clear();
  }
  dispose() {
    this.reset(), this._storage.onImageDeleted === this._wrappedOnImageDeleted && (this._storage.onImageDeleted = this._previousOnImageDeleted);
  }
  storeImage(e, t) {
    let i = e ?? this._nextImageId++, A = this._kittyIdToStorageId.get(i);
    return A !== void 0 && (this._storage.deleteImage(A), this._kittyIdToStorageId.delete(i), this._storageIdToKittyId.delete(A)), !this._images.has(i) && this._images.size >= O2._maxStoredImages && this._evictUndisplayedImages(), this._images.set(i, { ...t, id: i }), i;
  }
  addImage(e, t, i, A, r) {
    let o = this._kittyIdToStorageId.get(e);
    o !== void 0 && this._storageIdToKittyId.delete(o), this._addImageOpts.scrolling = i, this._addImageOpts.layer = A, this._addImageOpts.zIndex = r;
    let n = this._storage.addImage(t, this._addImageOpts);
    this._kittyIdToStorageId.set(e, n), this._storageIdToKittyId.set(n, e);
  }
  getImage(e) {
    return this._images.get(e);
  }
  deleteById(e) {
    this._images.delete(e);
    let t = this._kittyIdToStorageId.get(e);
    t !== void 0 && (this._storage.deleteImage(t), this._kittyIdToStorageId.delete(e), this._storageIdToKittyId.delete(t));
  }
  deleteAll() {
    this._images.clear();
    for (let e of this._kittyIdToStorageId.values()) this._storage.deleteImage(e);
    this._kittyIdToStorageId.clear(), this._storageIdToKittyId.clear();
  }
  get images() {
    return this._images;
  }
  get kittyIdToStorageId() {
    return this._kittyIdToStorageId;
  }
  get lastImageId() {
    return this._nextImageId - 1;
  }
  _evictUndisplayedImages() {
    for (let [e] of this._images) {
      if (this._images.size <= O2._maxStoredImages / 2) break;
      this._kittyIdToStorageId.has(e) || this._images.delete(e);
    }
  }
};
O._maxStoredImages = 256;
var se = O;
var x = R(Z());
var $e = R(Ve());
var Lt = 4194304;
var Le = x.PALETTE_ANSI_256;
Le.set(x.PALETTE_VT340_COLOR);
var ae = class {
  constructor(e, t, i) {
    this._opts = e;
    this._storage = t;
    this._coreTerminal = i;
    this._size = 0;
    this._aborted = false;
    (0, $e.DecoderAsync)({ memoryLimit: this._opts.pixelLimit * 4, palette: Le, paletteLimit: this._opts.sixelPaletteLimit }).then((A) => this._dec = A);
  }
  reset() {
    this._dec && (this._dec.release(), this._dec._palette.fill(0), this._dec.init(0, Le, this._opts.sixelPaletteLimit));
  }
  hook(e) {
    var _a;
    if (this._size = 0, this._aborted = false, this._dec) {
      let t = e.params[1] === 1 ? 0 : Rt(this._coreTerminal._core._inputHandler._curAttrData, (_a = this._coreTerminal._core._themeService) == null ? void 0 : _a.colors);
      this._dec.init(t, null, this._opts.sixelPaletteLimit);
    }
  }
  put(e, t, i) {
    if (!(this._aborted || !this._dec)) {
      if (this._size += i - t, this._size > this._opts.sixelSizeLimit) {
        console.warn("SIXEL: too much data, aborting"), this._aborted = true, this._dec.release();
        return;
      }
      try {
        this._dec.decode(e, t, i);
      } catch (A) {
        console.warn(`SIXEL: error while decoding image - ${A}`), this._aborted = true, this._dec.release();
      }
    }
  }
  unhook(e) {
    var _a;
    if (this._aborted || !e || !this._dec) return true;
    let t = this._dec.width, i = this._dec.height;
    if (!t || !i) return i && this._storage.advanceCursor(i), true;
    let A = D.createCanvas(void 0, t, i);
    return (_a = A.getContext("2d")) == null ? void 0 : _a.putImageData(new ImageData(this._dec.data8, t, i), 0, 0), this._dec.memoryUsage > Lt && this._dec.release(), this._storage.addImage(A), true;
  }
};
function Rt(s5, e) {
  let t = 0;
  if (!e) return t;
  if (s5.isInverse()) if (s5.isFgDefault()) t = oe(e.foreground.rgba);
  else if (s5.isFgRGB()) {
    let i = s5.constructor.toColorRGB(s5.getFgColor());
    t = (0, x.toRGBA8888)(...i);
  } else t = oe(e.ansi[s5.getFgColor()].rgba);
  else if (s5.isBgDefault()) t = oe(e.background.rgba);
  else if (s5.isBgRGB()) {
    let i = s5.constructor.toColorRGB(s5.getBgColor());
    t = (0, x.toRGBA8888)(...i);
  } else t = oe(e.ansi[s5.getBgColor()].rgba);
  return t;
}
function oe(s5) {
  return x.BIG_ENDIAN ? s5 : (s5 & 255) << 24 | (s5 >>> 8 & 255) << 16 | (s5 >>> 16 & 255) << 8 | s5 >>> 24 & 255;
}
var he = class {
  constructor(e, t, i, A) {
    this._storage = e;
    this._opts = t;
    this._renderer = i;
    this._terminal = A;
    this._addImageOpts = { scrolling: true, layer: "top", zIndex: 0, cursorPos: "vt340" };
  }
  addImage(e) {
    this._addImageOpts.scrolling = this._opts.sixelScrolling, this._storage.addImage(e, this._addImageOpts);
  }
  advanceCursor(e) {
    if (this._opts.sixelScrolling) {
      let t = this._renderer.cellSize;
      (t.width === -1 || t.height === -1) && (t = b);
      let i = Math.ceil(e / t.height);
      for (let A = 1; A < i; ++A) this._terminal._core._inputHandler.lineFeed();
    }
  }
};
var le = class {
  constructor(e) {
    this._storage = e;
    this._addImageOpts = { scrolling: true, layer: "top", zIndex: 0, cursorPos: "iip" };
  }
  addImage(e) {
    this._storage.addImage(e, this._addImageOpts);
  }
};
var et = { enableSizeReports: true, pixelLimit: 16777216, sixelSupport: true, sixelScrolling: true, sixelPaletteLimit: 4096, sixelSizeLimit: 33554432, storageLimit: 128, showPlaceholder: true, iipSupport: true, iipSizeLimit: 33554432, kittySupport: true, kittySizeLimit: 33554432 };
var tt = 4096;
var it = class {
  constructor(e) {
    this._disposables = [];
    this._handlers = /* @__PURE__ */ new Map();
    this._onImageAdded = new X();
    this.onImageAdded = this._onImageAdded.event;
    this._opts = Object.assign({}, et, e), this._defaultOpts = Object.assign({}, et, e);
  }
  dispose() {
    for (let e of this._disposables) e.dispose();
    this._disposables.length = 0, this._handlers.clear(), this._onImageAdded.dispose();
  }
  _disposeLater(...e) {
    for (let t of e) this._disposables.push(t);
  }
  activate(e) {
    if (this._terminal = e, this._renderer = new D(e), this._storage = new $(e, this._renderer, this._opts), this._storage.onImageAdded = () => this._onImageAdded.fire(), this._opts.enableSizeReports) {
      let t = e.options.windowOptions ?? {};
      t.getWinSizePixels = true, t.getCellSizePixels = true, t.getWinSizeChars = true, e.options.windowOptions = t;
    }
    if (this._disposeLater(this._renderer, this._storage, e.parser.registerCsiHandler({ prefix: "?", final: "h" }, (t) => this._decset(t)), e.parser.registerCsiHandler({ prefix: "?", final: "l" }, (t) => this._decrst(t)), e.parser.registerCsiHandler({ final: "c" }, (t) => this._da1(t)), e.parser.registerCsiHandler({ prefix: "?", final: "S" }, (t) => this._xtermGraphicsAttributes(t)), e.onRender((t) => {
      var _a;
      return (_a = this._storage) == null ? void 0 : _a.render(t);
    }), e.parser.registerCsiHandler({ intermediates: "!", final: "p" }, () => this.reset()), e.parser.registerEscHandler({ final: "c" }, () => this.reset()), e._core._inputHandler.onRequestReset(() => this.reset()), e.buffer.onBufferChange(() => {
      var _a;
      return (_a = this._storage) == null ? void 0 : _a.wipeAlternate();
    }), e.onResize((t) => {
      var _a;
      return (_a = this._storage) == null ? void 0 : _a.viewportResize(t);
    })), this._opts.sixelSupport) {
      let t = new he(this._storage, this._opts, this._renderer, e), i = new ae(this._opts, t, e);
      this._handlers.set("sixel", i), this._disposeLater(e._core._inputHandler._parser.registerDcsHandler({ final: "q" }, i));
    }
    if (this._opts.iipSupport) {
      let t = new le(this._storage), i = new ie(this._opts, this._renderer, t, e);
      this._handlers.set("iip", i), this._disposeLater(e._core._inputHandler._parser.registerOscHandler(1337, i));
    }
    if (this._opts.kittySupport) {
      let t = new se(this._storage), i = new Ae(this._opts, this._renderer, t, e);
      this._handlers.set("kitty", i), this._disposeLater(t, i, e._core._inputHandler._parser.registerApcHandler({ final: "G" }, i));
    }
  }
  reset() {
    var _a;
    this._opts.sixelScrolling = this._defaultOpts.sixelScrolling, this._opts.sixelPaletteLimit = this._defaultOpts.sixelPaletteLimit, (_a = this._storage) == null ? void 0 : _a.reset();
    for (let e of this._handlers.values()) e.reset();
    return false;
  }
  get storageLimit() {
    var _a;
    return ((_a = this._storage) == null ? void 0 : _a.getLimit()) || -1;
  }
  set storageLimit(e) {
    var _a;
    (_a = this._storage) == null ? void 0 : _a.setLimit(e), this._opts.storageLimit = e;
  }
  get storageUsage() {
    return this._storage ? this._storage.getUsage() : -1;
  }
  get showPlaceholder() {
    return this._opts.showPlaceholder;
  }
  set showPlaceholder(e) {
    var _a;
    this._opts.showPlaceholder = e, (_a = this._renderer) == null ? void 0 : _a.showPlaceholder(e);
  }
  getImageAtBufferCell(e, t) {
    var _a;
    return (_a = this._storage) == null ? void 0 : _a.getImageAtBufferCell(e, t);
  }
  extractTileAtBufferCell(e, t) {
    var _a;
    return (_a = this._storage) == null ? void 0 : _a.extractTileAtBufferCell(e, t);
  }
  _report(e) {
    var _a;
    (_a = this._terminal) == null ? void 0 : _a._core.input(e, false);
  }
  _decset(e) {
    for (let t = 0; t < e.length; ++t) e[t] === 80 && (this._opts.sixelScrolling = false);
    return false;
  }
  _decrst(e) {
    for (let t = 0; t < e.length; ++t) e[t] === 80 && (this._opts.sixelScrolling = true);
    return false;
  }
  _da1(e) {
    return e[0] ? true : this._opts.sixelSupport ? (this._report("\x1B[?62;4;9;22c"), true) : false;
  }
  _xtermGraphicsAttributes(e) {
    var _a, _b, _c, _d, _e, _f;
    if (e.length < 2) return true;
    if (e[0] === 1) switch (e[1]) {
      case 1:
        return this._report(`\x1B[?${e[0]};0;${this._opts.sixelPaletteLimit}S`), true;
      case 2:
        this._opts.sixelPaletteLimit = this._defaultOpts.sixelPaletteLimit, this._report(`\x1B[?${e[0]};0;${this._opts.sixelPaletteLimit}S`);
        for (let t of this._handlers.values()) t.reset();
        return true;
      case 3:
        return e.length > 2 && !(e[2] instanceof Array) && e[2] <= tt ? (this._opts.sixelPaletteLimit = e[2], this._report(`\x1B[?${e[0]};0;${this._opts.sixelPaletteLimit}S`)) : this._report(`\x1B[?${e[0]};2S`), true;
      case 4:
        return this._report(`\x1B[?${e[0]};0;${tt}S`), true;
      default:
        return this._report(`\x1B[?${e[0]};2S`), true;
    }
    if (e[0] === 2) switch (e[1]) {
      case 1:
        let t = (_b = (_a = this._renderer) == null ? void 0 : _a.dimensions) == null ? void 0 : _b.css.canvas.width, i = (_d = (_c = this._renderer) == null ? void 0 : _c.dimensions) == null ? void 0 : _d.css.canvas.height;
        if (!t || !i) {
          let r = b;
          t = (((_e = this._terminal) == null ? void 0 : _e.cols) || 80) * r.width, i = (((_f = this._terminal) == null ? void 0 : _f.rows) || 24) * r.height;
        }
        if (t * i < this._opts.pixelLimit) this._report(`\x1B[?${e[0]};0;${t.toFixed(0)};${i.toFixed(0)}S`);
        else {
          let r = Math.floor(Math.sqrt(this._opts.pixelLimit));
          this._report(`\x1B[?${e[0]};0;${r};${r}S`);
        }
        return true;
      case 4:
        let A = Math.floor(Math.sqrt(this._opts.pixelLimit));
        return this._report(`\x1B[?${e[0]};0;${A};${A}S`), true;
      default:
        return this._report(`\x1B[?${e[0]};2S`), true;
    }
    return this._report(`\x1B[?${e[0]};1S`), true;
  }
};
export {
  it as ImageAddon
};
/*! Bundled license information:

@xterm/addon-image/lib/addon-image.mjs:
  (**
   * Copyright (c) 2014-2024 The xterm.js authors. All rights reserved.
   * @license MIT
   *
   * Copyright (c) 2012-2013, Christopher Jeffrey (MIT License)
   * @license MIT
   *
   * Originally forked from (with the author's permission):
   *   Fabrice Bellard's javascript vt100 for jslinux:
   *   http://bellard.org/jslinux/
   *   Copyright (c) 2011 Fabrice Bellard
   *)
*/
//# sourceMappingURL=@xterm_addon-image.js.map
