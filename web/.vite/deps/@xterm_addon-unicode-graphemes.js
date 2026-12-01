import "./chunk-DC5AMYBS.js";

// node_modules/@xterm/addon-unicode-graphemes/lib/addon-unicode-graphemes.mjs
function H(t2) {
  return { dispose: t2 };
}
var v = class {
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
var y = class {
  constructor() {
    this._store = new v();
  }
  dispose() {
    this._store.dispose();
  }
  _register(e) {
    return this._store.add(e);
  }
};
y.None = Object.freeze({ dispose() {
} });
var A = class {
  constructor() {
    this._listeners = [];
    this._disposed = false;
  }
  get event() {
    return this._event ? this._event : (this._event = (e, r, i) => {
      if (this._disposed) return H(() => {
      });
      let n = { fn: e, thisArgs: r };
      this._listeners = this._listeners.slice(), this._listeners.push(n);
      let s = H(() => {
        let o = this._listeners.indexOf(n);
        o !== -1 && (this._listeners = this._listeners.slice(), this._listeners.splice(o, 1));
      });
      return i && (Array.isArray(i) ? i.push(s) : i.add(s)), s;
    }, this._event);
  }
  fire(e) {
    if (this._disposed || !this._listeners.length) return;
    if (this._listeners.length === 1) {
      this._listeners[0].fn.call(this._listeners[0].thisArgs, e);
      return;
    }
    let r = this._listeners;
    for (let i = 0, n = r.length; i < n; ++i) r[i].fn.call(r[i].thisArgs, e);
  }
  dispose() {
    this._disposed || (this._disposed = true, this._listeners.length = 0);
  }
};
var ve;
((n) => {
  function t2(s, o) {
    return s((a) => o.fire(a));
  }
  n.forward = t2;
  function e(s, o) {
    return (a, u, c) => s((b) => a.call(u, o(b)), void 0, c);
  }
  n.map = e;
  function r(...s) {
    return (o, a, u) => {
      let c = new v();
      for (let b of s) c.add(b((g) => o.call(a, g)));
      return u && (Array.isArray(u) ? u.push(c) : u.add(c)), c;
    };
  }
  n.any = r;
  function i(s, o, a) {
    return o(a), s((u) => o(u));
  }
  n.runAndSubscribe = i;
})(ve || (ve = {}));
var p = class t {
  constructor() {
    this._providers = /* @__PURE__ */ Object.create(null);
    this._active = "";
    this._onChange = new A();
    this.onChange = this._onChange.event;
  }
  static extractShouldJoin(e) {
    return (e & 1) !== 0;
  }
  static extractWidth(e) {
    return e >> 1 & 3;
  }
  static extractCharKind(e) {
    return e >> 3;
  }
  static createPropertyValue(e, r, i = false) {
    return (e & 16777215) << 3 | (r & 3) << 1 | (i ? 1 : 0);
  }
  dispose() {
    this._onChange.dispose();
  }
  get versions() {
    return Object.keys(this._providers);
  }
  get activeVersion() {
    return this._active;
  }
  set activeVersion(e) {
    if (!this._providers[e]) throw new Error(`unknown Unicode version "${e}"`);
    this._active = e, this._activeProvider = this._providers[e], this._onChange.fire(e);
  }
  register(e) {
    this._providers[e.version] = e, this._active || (this.activeVersion = e.version);
  }
  wcwidth(e) {
    return this._activeProvider.wcwidth(e);
  }
  getStringCellWidth(e) {
    let r = 0, i = 0, n = e.length;
    for (let s = 0; s < n; ++s) {
      let o = e.charCodeAt(s);
      if (55296 <= o && o <= 56319) {
        if (++s >= n) return r + this.wcwidth(o);
        let c = e.charCodeAt(s);
        56320 <= c && c <= 57343 ? o = (o - 55296) * 1024 + c - 56320 + 65536 : r += this.wcwidth(c);
      }
      let a = this.charProperties(o, i), u = t.extractWidth(a);
      t.extractShouldJoin(a) && (u -= t.extractWidth(i)), r += u, i = a;
    }
    return r;
  }
  charProperties(e, r) {
    return this._activeProvider.charProperties(e, r);
  }
};
var w = 0;
var q = -3;
var d = class {
  constructor() {
    this.table = new Uint16Array(16);
    this.trans = new Uint16Array(288);
  }
};
var D = class {
  constructor(e, r) {
    this.tag = 0;
    this.bitcount = 0;
    this.destLen = 0;
    this.sourceIndex = 0;
    this.source = e, this.dest = r, this.ltree = new d(), this.dtree = new d();
  }
};
var Z = new d();
var Q = new d();
var L = new Uint8Array(30);
var R = new Uint16Array(30);
var $ = new Uint8Array(30);
var ee = new Uint16Array(30);
var _e = new Uint8Array([16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15]);
var F = new d();
var l = new Uint8Array(320);
function re(t2, e, r, i) {
  var n, s;
  for (n = 0; n < r; ++n) t2[n] = 0;
  for (n = 0; n < 30 - r; ++n) t2[n + r] = n / r | 0;
  for (s = i, n = 0; n < 30; ++n) e[n] = s, s += 1 << t2[n];
}
function Ae(t2, e) {
  var r;
  for (r = 0; r < 7; ++r) t2.table[r] = 0;
  for (t2.table[7] = 24, t2.table[8] = 152, t2.table[9] = 112, r = 0; r < 24; ++r) t2.trans[r] = 256 + r;
  for (r = 0; r < 144; ++r) t2.trans[24 + r] = r;
  for (r = 0; r < 8; ++r) t2.trans[168 + r] = 280 + r;
  for (r = 0; r < 112; ++r) t2.trans[176 + r] = 144 + r;
  for (r = 0; r < 5; ++r) e.table[r] = 0;
  for (e.table[5] = 32, r = 0; r < 32; ++r) e.trans[r] = r;
}
var k = new Uint16Array(16);
function U(t2, e, r, i) {
  var n, s;
  for (n = 0; n < 16; ++n) t2.table[n] = 0;
  for (n = 0; n < i; ++n) t2.table[e[r + n]]++;
  for (t2.table[0] = 0, s = 0, n = 0; n < 16; ++n) k[n] = s, s += t2.table[n];
  for (n = 0; n < i; ++n) e[r + n] && (t2.trans[k[e[r + n]]++] = n);
}
function xe(t2) {
  t2.bitcount-- || (t2.tag = t2.source[t2.sourceIndex++], t2.bitcount = 7);
  var e = t2.tag & 1;
  return t2.tag >>>= 1, e;
}
function f(t2, e, r) {
  if (!e) return r;
  for (; t2.bitcount < 24; ) t2.tag |= t2.source[t2.sourceIndex++] << t2.bitcount, t2.bitcount += 8;
  var i = t2.tag & 65535 >>> 16 - e;
  return t2.tag >>>= e, t2.bitcount -= e, i + r;
}
function B(t2, e) {
  for (; t2.bitcount < 24; ) t2.tag |= t2.source[t2.sourceIndex++] << t2.bitcount, t2.bitcount += 8;
  var r = 0, i = 0, n = 0, s = t2.tag;
  do
    i = 2 * i + (s & 1), s >>>= 1, ++n, r += e.table[n], i -= e.table[n];
  while (i >= 0);
  return t2.tag = s, t2.bitcount -= n, e.trans[r + i];
}
function Ee(t2, e, r) {
  var i, n, s, o, a, u;
  for (i = f(t2, 5, 257), n = f(t2, 5, 1), s = f(t2, 4, 4), o = 0; o < 19; ++o) l[o] = 0;
  for (o = 0; o < s; ++o) {
    var c = f(t2, 3, 0);
    l[_e[o]] = c;
  }
  for (U(F, l, 0, 19), a = 0; a < i + n; ) {
    var b = B(t2, F);
    switch (b) {
      case 16:
        var g = l[a - 1];
        for (u = f(t2, 2, 3); u; --u) l[a++] = g;
        break;
      case 17:
        for (u = f(t2, 3, 3); u; --u) l[a++] = 0;
        break;
      case 18:
        for (u = f(t2, 7, 11); u; --u) l[a++] = 0;
        break;
      default:
        l[a++] = b;
        break;
    }
  }
  U(e, l, 0, i), U(r, l, i, n);
}
function Y(t2, e, r) {
  for (; ; ) {
    var i = B(t2, e);
    if (i === 256) return w;
    if (i < 256) t2.dest[t2.destLen++] = i;
    else {
      var n, s, o, a;
      for (i -= 257, n = f(t2, L[i], R[i]), s = B(t2, r), o = t2.destLen - f(t2, $[s], ee[s]), a = o; a < o + n; ++a) t2.dest[t2.destLen++] = t2.dest[a];
    }
  }
}
function Te(t2) {
  for (var e, r, i; t2.bitcount > 8; ) t2.sourceIndex--, t2.bitcount -= 8;
  if (e = t2.source[t2.sourceIndex + 1], e = 256 * e + t2.source[t2.sourceIndex], r = t2.source[t2.sourceIndex + 3], r = 256 * r + t2.source[t2.sourceIndex + 2], e !== (~r & 65535)) return q;
  for (t2.sourceIndex += 4, i = e; i; --i) t2.dest[t2.destLen++] = t2.source[t2.sourceIndex++];
  return t2.bitcount = 0, w;
}
function me(t2, e) {
  var r = new D(t2, e), i, n, s;
  do {
    switch (i = xe(r), n = f(r, 2, 0), n) {
      case 0:
        s = Te(r);
        break;
      case 1:
        s = Y(r, Z, Q);
        break;
      case 2:
        Ee(r, r.ltree, r.dtree), s = Y(r, r.ltree, r.dtree);
        break;
      default:
        s = q;
    }
    if (s !== w) throw new Error("Data error");
  } while (!i);
  return r.destLen < r.dest.length ? typeof r.dest.slice == "function" ? r.dest.slice(0, r.destLen) : r.dest.subarray(0, r.destLen) : r.dest;
}
Ae(Z, Q);
re(L, R, 4, 3);
re($, ee, 2, 1);
L[28] = 0;
R[28] = 258;
var S = me;
var M = 11;
var h = 5;
var Ie = M - h;
var Pe = 65536 >> M;
var ge = 1 << Ie;
var ye = ge - 1;
var x = 2;
var He = 1 << h;
var O = He - 1;
var te = 65536 >> h;
var Ue = 1024 >> h;
var De = te + Ue;
var Be = De;
var we = 32;
var Le = Be + we;
var Re = 1 << x;
var Se = new Uint8Array(new Uint32Array([305419896]).buffer)[0] === 18;
var N = class {
  constructor(e) {
    let r = new DataView(e.buffer, e.byteOffset, e.byteLength);
    this.highStart = r.getUint32(0, true), this.errorValue = r.getUint32(4, true);
    let i = r.getUint32(8, true);
    if (e = e.subarray(12), e = S(e, new Uint8Array(i)), e = S(e, new Uint8Array(i)), Se) {
      let n = e.length;
      for (let s = 0; s < n; s += 4) {
        let o = e[s];
        e[s] = e[s + 3], e[s + 3] = o;
        let a = e[s + 1];
        e[s + 1] = e[s + 2], e[s + 2] = a;
      }
    }
    this.data = new Uint32Array(e.buffer);
  }
  get(e) {
    let r;
    return e < 0 || e > 1114111 ? this.errorValue : e < 55296 || e > 56319 && e <= 65535 ? (r = (this.data[e >> h] << x) + (e & O), this.data[r]) : e <= 65535 ? (r = (this.data[te + (e - 55296 >> h)] << x) + (e & O), this.data[r]) : e < this.highStart ? (r = this.data[Le - Pe + (e >> M)], r = this.data[r + (e >> h & ye)], r = (r << x) + (e & O), this.data[r]) : this.data[this.data.length - Re];
  }
};
var ne = N;
var Oe = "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";
function Ne(t2) {
  if (typeof Buffer < "u") return Buffer.from(t2, "base64");
  let e = atob(t2), r = new Uint8Array(e.length);
  for (let i = 0; i < r.length; ++i) r[i] = e.charCodeAt(i);
  return r;
}
var Me = new ne(Ne(Oe));
var T = 15;
var m = 0;
var Ke = 48;
var We = 4;
var ae = 192;
var ue = 6;
var ce = 0;
var X = 1;
var I = 2;
var C = 3;
var Ve = 4;
var K = 5;
var W = 6;
var V = 7;
var ie = 8;
var G = 9;
var le = 10;
var fe = 11;
var J = 32;
var se = 12;
var pe = 13;
var E = 14;
var de = 15;
var oe = 1;
var Ge = 2;
var Ce = 3;
function j(t2) {
  return (t2 & Ke) >> We;
}
function he(t2, e) {
  let r = (t2 & T) >> m, i = Xe(e), n = (e & ae) >> ue;
  if (Je(r, i)) {
    if (i === C) return J;
    if (r === fe || r === se) {
      if (i === I) return se + 16;
      if (i === le) return pe + 16;
    }
    return n === oe || n === Ge && r === E ? E + 16 : i + 16;
  } else return n === oe ? E - 16 : i - 16;
}
function Xe(t2) {
  return (t2 & ae) >> ue === Ce ? de : (t2 & T) >> m;
}
function Je(t2, e) {
  return t2 >= K && t2 <= G && (t2 == K && (e == K || e == W || e == ie || e == G) || (t2 == ie || t2 == W) && (e == W || e == V) || (t2 == G || t2 == V) && e == V) || e == I || e == le || t2 == X || e == Ve || t2 == E && e == de || t2 == pe && e == fe || e == C && t2 == C;
}
function z(t2) {
  return Me.get(t2);
}
var P = class P2 {
  constructor(e = true) {
    this.ambiguousCharsAreWide = false;
    this.version = e ? "15-graphemes" : "15", this.handleGraphemes = e;
  }
  charProperties(e, r) {
    if (e >= 32 && e < 127 && r >> 3 === 0) return P2._plainNarrowProperties;
    let i = z(e), n = j(i), s = false;
    if (n >= 2 ? n = n === 3 || this.ambiguousCharsAreWide || e === 65039 ? 2 : 1 : n = 1, r !== 0) {
      let o = p.extractWidth(r);
      this.handleGraphemes ? i = he(p.extractCharKind(r), i) : i = n === 0 ? 1 : 0, s = i > 0, s && (o > n ? n = o : i === J && (n = 2));
    }
    return p.createPropertyValue(i, n, s);
  }
  wcwidth(e) {
    let r = z(e), i = j(r), n = (r & T) >> m;
    return n === I || n === X ? 0 : i >= 2 && (i === 3 || this.ambiguousCharsAreWide) ? 2 : 1;
  }
};
P._plainNarrowProperties = p.createPropertyValue(ce, 1, false);
var _ = P;
var be = class {
  constructor() {
    this._oldVersion = "";
  }
  activate(e) {
    this._provider15 ?? (this._provider15 = new _(false)), this._provider15Graphemes ?? (this._provider15Graphemes = new _(true));
    let r = e.unicode;
    this._unicode = r, r.register(this._provider15), r.register(this._provider15Graphemes), this._oldVersion = r.activeVersion, r.activeVersion = "15-graphemes";
  }
  dispose() {
    this._unicode && (this._unicode.activeVersion = this._oldVersion);
  }
};
export {
  be as UnicodeGraphemesAddon
};
/*! Bundled license information:

@xterm/addon-unicode-graphemes/lib/addon-unicode-graphemes.mjs:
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
//# sourceMappingURL=@xterm_addon-unicode-graphemes.js.map
