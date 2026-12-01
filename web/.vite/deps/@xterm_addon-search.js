import "./chunk-DC5AMYBS.js";

// node_modules/@xterm/addon-search/lib/addon-search.mjs
function _(c) {
  return { dispose: c };
}
function D(c) {
  if (!c) return c;
  if (Array.isArray(c)) {
    for (let i of c) i.dispose();
    return [];
  }
  return c.dispose(), c;
}
function E(...c) {
  return _(() => D(c));
}
var S = class {
  constructor() {
    this._disposables = /* @__PURE__ */ new Set();
    this._isDisposed = false;
  }
  get isDisposed() {
    return this._isDisposed;
  }
  add(i) {
    return this._isDisposed ? i.dispose() : this._disposables.add(i), i;
  }
  dispose() {
    if (!this._isDisposed) {
      this._isDisposed = true;
      for (let i of this._disposables) i.dispose();
      this._disposables.clear();
    }
  }
  clear() {
    for (let i of this._disposables) i.dispose();
    this._disposables.clear();
  }
};
var b = class {
  constructor() {
    this._store = new S();
  }
  dispose() {
    this._store.dispose();
  }
  _register(i) {
    return this._store.add(i);
  }
};
b.None = Object.freeze({ dispose() {
} });
var v = class {
  constructor() {
    this._isDisposed = false;
  }
  get value() {
    return this._isDisposed ? void 0 : this._value;
  }
  set value(i) {
    var _a;
    this._isDisposed || i === this._value || ((_a = this._value) == null ? void 0 : _a.dispose(), this._value = i);
  }
  clear() {
    this.value = void 0;
  }
  dispose() {
    var _a;
    this._isDisposed = true, (_a = this._value) == null ? void 0 : _a.dispose(), this._value = void 0;
  }
};
var I = class {
  constructor() {
    this._listeners = [];
    this._disposed = false;
  }
  get event() {
    return this._event ? this._event : (this._event = (i, e, t) => {
      if (this._disposed) return _(() => {
      });
      let r = { fn: i, thisArgs: e };
      this._listeners = this._listeners.slice(), this._listeners.push(r);
      let s = _(() => {
        let n = this._listeners.indexOf(r);
        n !== -1 && (this._listeners = this._listeners.slice(), this._listeners.splice(n, 1));
      });
      return t && (Array.isArray(t) ? t.push(s) : t.add(s)), s;
    }, this._event);
  }
  fire(i) {
    if (this._disposed || !this._listeners.length) return;
    if (this._listeners.length === 1) {
      this._listeners[0].fn.call(this._listeners[0].thisArgs, i);
      return;
    }
    let e = this._listeners;
    for (let t = 0, r = e.length; t < r; ++t) e[t].fn.call(e[t].thisArgs, i);
  }
  dispose() {
    this._disposed || (this._disposed = true, this._listeners.length = 0);
  }
};
var W;
((r) => {
  function c(s, n) {
    return s((a) => n.fire(a));
  }
  r.forward = c;
  function i(s, n) {
    return (a, o, l) => s((h) => a.call(o, n(h)), void 0, l);
  }
  r.map = i;
  function e(...s) {
    return (n, a, o) => {
      let l = new S();
      for (let h of s) l.add(h((p) => n.call(a, p)));
      return o && (Array.isArray(o) ? o.push(l) : o.add(l)), l;
    };
  }
  r.any = e;
  function t(s, n, a) {
    return n(a), s((o) => n(o));
  }
  r.runAndSubscribe = t;
})(W || (W = {}));
function T(c, i = 0, e) {
  let t = setTimeout(() => {
    c(), e && r.dispose();
  }, i), r = _(() => {
    clearTimeout(t);
  });
  return e == null ? void 0 : e.add(r), r;
}
var C = class extends b {
  constructor(e) {
    super();
    this._terminal = e;
    this._linesCacheTimeout = this._register(new v());
    this._linesCacheDisposables = this._register(new v());
    this._lastAccessTimestamp = 0;
    this._register(_(() => this._destroyLinesCache()));
  }
  initLinesCache() {
    this._linesCache || (this._linesCache = new Array(this._terminal.buffer.active.length), this._linesCacheDisposables.value = E(this._terminal.onLineFeed(() => this._destroyLinesCache()), this._terminal.onCursorMove(() => this._destroyLinesCache()), this._terminal.onResize(() => this._destroyLinesCache()))), this._lastAccessTimestamp = Date.now(), this._linesCacheTimeout.value || this._scheduleLinesCacheTimeout(15e3);
  }
  _destroyLinesCache() {
    this._linesCache = void 0, this._lastAccessTimestamp = 0, this._linesCacheDisposables.clear(), this._linesCacheTimeout.clear();
  }
  _scheduleLinesCacheTimeout(e) {
    this._linesCacheTimeout.value = T(() => {
      if (!this._linesCache) return;
      let r = Date.now() - this._lastAccessTimestamp;
      if (r >= 15e3) {
        this._destroyLinesCache();
        return;
      }
      this._scheduleLinesCacheTimeout(15e3 - r);
    }, e);
  }
  getLineFromCache(e) {
    var _a;
    return (_a = this._linesCache) == null ? void 0 : _a[e];
  }
  setLineInCache(e, t) {
    this._linesCache && (this._linesCache[e] = t);
  }
  translateBufferLineToStringWithWrap(e, t) {
    var _a;
    let r = [], s = [0], n = this._terminal.buffer.active.getLine(e);
    for (; n; ) {
      let a = this._terminal.buffer.active.getLine(e + 1), o = a ? a.isWrapped : false, l = n.translateToString(!o && t);
      if (o && a) {
        let h = n.getCell(n.length - 1);
        h && h.getCode() === 0 && h.getWidth() === 1 && ((_a = a.getCell(0)) == null ? void 0 : _a.getWidth()) === 2 && (l = l.slice(0, -1));
      }
      if (r.push(l), o) s.push(s[s.length - 1] + l.length);
      else break;
      e++, n = a;
    }
    return [r.join(""), s];
  }
};
var x = class {
  get cachedSearchTerm() {
    return this._cachedSearchTerm;
  }
  set cachedSearchTerm(i) {
    this._cachedSearchTerm = i;
  }
  get lastSearchOptions() {
    return this._lastSearchOptions;
  }
  set lastSearchOptions(i) {
    this._lastSearchOptions = i;
  }
  isValidSearchTerm(i) {
    return !!(i && i.length > 0);
  }
  didOptionsChange(i) {
    return this._lastSearchOptions ? i ? this._lastSearchOptions.caseSensitive !== i.caseSensitive || this._lastSearchOptions.regex !== i.regex || this._lastSearchOptions.wholeWord !== i.wholeWord : false : true;
  }
  shouldUpdateHighlighting(i, e) {
    return (e == null ? void 0 : e.decorations) ? this._cachedSearchTerm === void 0 || i !== this._cachedSearchTerm || this.didOptionsChange(e) : false;
  }
  clearCachedTerm() {
    this._cachedSearchTerm = void 0;
  }
  reset() {
    this._cachedSearchTerm = void 0, this._lastSearchOptions = void 0;
  }
};
var R = class {
  constructor(i, e) {
    this._terminal = i;
    this._lineCache = e;
  }
  find(i, e, t, r) {
    if (!i || i.length === 0) {
      this._terminal.clearSelection();
      return;
    }
    if (t >= this._terminal.cols) throw new Error(`Invalid col: ${t} to search in terminal of ${this._terminal.cols} cols`);
    this._lineCache.initLinesCache();
    let s = { startRow: e, startCol: t }, n = this._findInLine(i, s, r);
    if (!n) for (let a = e + 1; a < this._terminal.buffer.active.baseY + this._terminal.rows && (s.startRow = a, s.startCol = 0, n = this._findInLine(i, s, r), !n); a++) ;
    return n;
  }
  findNextWithSelection(i, e, t) {
    if (!i || i.length === 0) {
      this._terminal.clearSelection();
      return;
    }
    let r = this._terminal.getSelectionPosition();
    this._terminal.clearSelection();
    let s = 0, n = 0;
    r && (t === i ? (s = r.end.x, n = r.end.y) : (s = r.start.x, n = r.start.y)), this._lineCache.initLinesCache();
    let a = { startRow: n, startCol: s }, o = this._findInLine(i, a, e);
    if (!o) for (let l = n + 1; l < this._terminal.buffer.active.baseY + this._terminal.rows && (a.startRow = l, a.startCol = 0, o = this._findInLine(i, a, e), !o); l++) ;
    if (!o && n !== 0) for (let l = 0; l < n && (a.startRow = l, a.startCol = 0, o = this._findInLine(i, a, e), !o); l++) ;
    return !o && r && (a.startRow = r.start.y, a.startCol = 0, o = this._findInLine(i, a, e)), o;
  }
  findPreviousWithSelection(i, e, t) {
    if (!i || i.length === 0) {
      this._terminal.clearSelection();
      return;
    }
    let r = this._terminal.getSelectionPosition();
    this._terminal.clearSelection();
    let s = this._terminal.buffer.active.baseY + this._terminal.rows - 1, n = this._terminal.cols, a = true;
    this._lineCache.initLinesCache();
    let o = { startRow: s, startCol: n }, l;
    if (r && (o.startRow = s = r.start.y, o.startCol = r.start.x, t !== i && (l = this._findInLine(i, o, e, false), l || (o.startRow = s = r.end.y, o.startCol = r.end.x))), l ?? (l = this._findInLine(i, o, e, a)), !l) {
      o.startCol = Math.max(o.startCol, this._terminal.cols);
      for (let h = s - 1; h >= 0 && (o.startRow = h, l = this._findInLine(i, o, e, a), !l); h--) ;
    }
    if (!l && s !== this._terminal.buffer.active.baseY + this._terminal.rows - 1) for (let h = this._terminal.buffer.active.baseY + this._terminal.rows - 1; h >= s && (o.startRow = h, l = this._findInLine(i, o, e, a), !l); h--) ;
    return l;
  }
  _isWholeWord(i, e, t) {
    return (i === 0 || " ~!@#$%^&*()+`-=[]{}|\\;:\"',./<>?".includes(e[i - 1])) && (i + t.length === e.length || " ~!@#$%^&*()+`-=[]{}|\\;:\"',./<>?".includes(e[i + t.length]));
  }
  _findInLine(i, e, t = {}, r = false) {
    var _a;
    let s = e.startRow, n = e.startCol;
    if ((_a = this._terminal.buffer.active.getLine(s)) == null ? void 0 : _a.isWrapped) {
      if (r) {
        e.startCol += this._terminal.cols;
        return;
      }
      return e.startRow--, e.startCol += this._terminal.cols, this._findInLine(i, e, t);
    }
    let o = this._lineCache.getLineFromCache(s);
    o || (o = this._lineCache.translateBufferLineToStringWithWrap(s, true), this._lineCache.setLineInCache(s, o));
    let [l, h] = o, p = this._bufferColsToStringOffset(s, n), m = i, g = l;
    t.regex || (m = t.caseSensitive ? i : i.toLowerCase(), g = t.caseSensitive ? l : l.toLowerCase());
    let f = -1;
    if (t.regex) {
      let u = RegExp(m, t.caseSensitive ? "g" : "gi"), d;
      if (r) for (; d = u.exec(g.slice(0, p)); ) f = u.lastIndex - d[0].length, i = d[0], u.lastIndex -= i.length - 1;
      else d = u.exec(g.slice(p)), d && d[0].length > 0 && (f = p + (u.lastIndex - d[0].length), i = d[0]);
    } else r ? p - m.length >= 0 && (f = g.lastIndexOf(m, p - m.length)) : f = g.indexOf(m, p);
    if (f >= 0) {
      if (t.wholeWord && !this._isWholeWord(f, g, i)) return;
      let u = 0;
      for (; u < h.length - 1 && f >= h[u + 1]; ) u++;
      let d = u;
      for (; d < h.length - 1 && f + i.length >= h[d + 1]; ) d++;
      let O = f - h[u], k = f + i.length - h[d], y = this._stringLengthToBufferSize(s + u, O), M = this._stringLengthToBufferSize(s + d, k) - y + this._terminal.cols * (d - u);
      return { term: i, col: y, row: s + u, size: M };
    }
  }
  _stringLengthToBufferSize(i, e) {
    let t = this._terminal.buffer.active.getLine(i);
    if (!t) return 0;
    for (let r = 0; r < e; r++) {
      let s = t.getCell(r);
      if (!s) break;
      let n = s.getChars();
      n.length > 1 && (e -= n.length - 1);
      let a = t.getCell(r + 1);
      a && a.getWidth() === 0 && e++;
    }
    return e;
  }
  _bufferColsToStringOffset(i, e) {
    let t = i, r = 0, s = this._terminal.buffer.active.getLine(t);
    for (; e > 0 && s; ) {
      for (let n = 0; n < e && n < this._terminal.cols; n++) {
        let a = s.getCell(n);
        if (!a) break;
        a.getWidth() && (r += a.getCode() === 0 ? 1 : a.getChars().length);
      }
      if (t++, s = this._terminal.buffer.active.getLine(t), s && !s.isWrapped) break;
      e -= this._terminal.cols;
    }
    return r;
  }
};
var w = class extends b {
  constructor(e) {
    super();
    this._terminal = e;
    this._highlightDecorations = [];
    this._highlightedLines = /* @__PURE__ */ new Set();
    this._register(_(() => this.clearHighlightDecorations()));
  }
  createHighlightDecorations(e, t) {
    this.clearHighlightDecorations();
    for (let r of e) {
      let s = this._createResultDecorations(r, t, false);
      if (s) for (let n of s) this._storeDecoration(n, r);
    }
  }
  createActiveDecoration(e, t) {
    let r = this._createResultDecorations(e, t, true);
    if (r) return { decorations: r, match: e, dispose() {
      D(r);
    } };
  }
  clearHighlightDecorations() {
    D(this._highlightDecorations), this._highlightDecorations = [], this._highlightedLines.clear();
  }
  _storeDecoration(e, t) {
    this._highlightedLines.add(e.marker.line), this._highlightDecorations.push({ decoration: e, match: t, dispose() {
      e.dispose();
    } });
  }
  _applyStyles(e, t, r) {
    e.classList.contains("xterm-find-result-decoration") || (e.classList.add("xterm-find-result-decoration"), t && (e.style.outline = `1px solid ${t}`)), r && e.classList.add("xterm-find-active-result-decoration");
  }
  _createResultDecorations(e, t, r) {
    let s = [], n = e.col, a = e.size, o = -this._terminal.buffer.active.baseY - this._terminal.buffer.active.cursorY + e.row;
    for (; a > 0; ) {
      let h = Math.min(this._terminal.cols - n, a);
      s.push([o, n, h]), n = 0, a -= h, o++;
    }
    let l = [];
    for (let h of s) {
      let p = this._terminal.registerMarker(h[0]), m = this._terminal.registerDecoration({ marker: p, x: h[1], width: h[2], layer: r ? "top" : "bottom", backgroundColor: r ? t.activeMatchBackground : t.matchBackground, overviewRulerOptions: this._highlightedLines.has(p.line) ? void 0 : { color: r ? t.activeMatchColorOverviewRuler : t.matchOverviewRuler, position: "center" } });
      if (m) {
        let g = [];
        g.push(p), g.push(m.onRender((f) => this._applyStyles(f, r ? t.activeMatchBorder : t.matchBorder, false))), g.push(m.onDispose(() => D(g))), l.push(m);
      }
    }
    return l.length === 0 ? void 0 : l;
  }
};
var L = class extends b {
  constructor() {
    super(...arguments);
    this._searchResults = [];
    this._onDidChangeResults = this._register(new I());
  }
  get onDidChangeResults() {
    return this._onDidChangeResults.event;
  }
  get searchResults() {
    return this._searchResults;
  }
  get selectedDecoration() {
    return this._selectedDecoration;
  }
  set selectedDecoration(e) {
    this._selectedDecoration = e;
  }
  updateResults(e, t) {
    this._searchResults = e.slice(0, t);
  }
  clearResults() {
    this._searchResults = [];
  }
  clearSelectedDecoration() {
    this._selectedDecoration && (this._selectedDecoration.dispose(), this._selectedDecoration = void 0);
  }
  findResultIndex(e) {
    for (let t = 0; t < this._searchResults.length; t++) {
      let r = this._searchResults[t];
      if (r.row === e.row && r.col === e.col && r.size === e.size) return t;
    }
    return -1;
  }
  fireResultsChanged(e) {
    if (!e) return;
    let t = -1;
    this._selectedDecoration && (t = this.findResultIndex(this._selectedDecoration.match)), this._onDidChangeResults.fire({ resultIndex: t, resultCount: this._searchResults.length });
  }
  reset() {
    this.clearSelectedDecoration(), this.clearResults();
  }
};
var A = class extends b {
  constructor(e) {
    super();
    this._highlightTimeout = this._register(new v());
    this._lineCache = this._register(new v());
    this._state = new x();
    this._resultTracker = this._register(new L());
    this._onAfterSearch = this._register(new I());
    this.onAfterSearch = this._onAfterSearch.event;
    this._onBeforeSearch = this._register(new I());
    this.onBeforeSearch = this._onBeforeSearch.event;
    this._highlightLimit = (e == null ? void 0 : e.highlightLimit) ?? 1e3;
  }
  get onDidChangeResults() {
    return this._resultTracker.onDidChangeResults;
  }
  activate(e) {
    this._terminal = e, this._lineCache.value = new C(e), this._engine = new R(e, this._lineCache.value), this._decorationManager = new w(e), this._register(this._terminal.onWriteParsed(() => this._updateMatches())), this._register(this._terminal.onResize(() => this._updateMatches())), this._register(_(() => this.clearDecorations()));
  }
  _updateMatches() {
    var _a;
    this._highlightTimeout.clear(), this._state.cachedSearchTerm && ((_a = this._state.lastSearchOptions) == null ? void 0 : _a.decorations) && (this._highlightTimeout.value = T(() => {
      let e = this._state.cachedSearchTerm;
      this._state.clearCachedTerm(), this.findPrevious(e, { ...this._state.lastSearchOptions, incremental: true }, { noScroll: true });
    }, 200));
  }
  clearDecorations(e) {
    var _a;
    this._resultTracker.clearSelectedDecoration(), (_a = this._decorationManager) == null ? void 0 : _a.clearHighlightDecorations(), this._resultTracker.clearResults(), e || this._state.clearCachedTerm();
  }
  clearActiveDecoration() {
    this._resultTracker.clearSelectedDecoration();
  }
  findNext(e, t, r) {
    if (!this._terminal || !this._engine) throw new Error("Cannot use addon until it has been loaded");
    this._onBeforeSearch.fire(), this._state.lastSearchOptions = t, this._state.shouldUpdateHighlighting(e, t) && this._highlightAllMatches(e, t);
    let s = this._findNextAndSelect(e, t, r);
    return this._fireResults(t), this._state.cachedSearchTerm = e, this._onAfterSearch.fire(), s;
  }
  _highlightAllMatches(e, t) {
    if (!this._terminal || !this._engine || !this._decorationManager) throw new Error("Cannot use addon until it has been loaded");
    if (!this._state.isValidSearchTerm(e)) {
      this.clearDecorations();
      return;
    }
    this.clearDecorations(true);
    let r = [], s, n = this._engine.find(e, 0, 0, t);
    for (; n && ((s == null ? void 0 : s.row) !== n.row || (s == null ? void 0 : s.col) !== n.col) && !(r.length >= this._highlightLimit); ) {
      s = n, r.push(s);
      let a = this._terminal.cols, o = s.col + s.size, l = s.row;
      o >= a && (l += Math.floor(o / a), o = o % a), n = this._engine.find(e, l, o, t);
    }
    this._resultTracker.updateResults(r, this._highlightLimit), t.decorations && this._decorationManager.createHighlightDecorations(r, t.decorations);
  }
  _findNextAndSelect(e, t, r) {
    if (!this._terminal || !this._engine) return false;
    if (!this._state.isValidSearchTerm(e)) return this._terminal.clearSelection(), this.clearDecorations(), false;
    let s = this._engine.findNextWithSelection(e, t, this._state.cachedSearchTerm);
    return this._selectResult(s, t == null ? void 0 : t.decorations, r == null ? void 0 : r.noScroll);
  }
  findPrevious(e, t, r) {
    if (!this._terminal || !this._engine) throw new Error("Cannot use addon until it has been loaded");
    this._onBeforeSearch.fire(), this._state.lastSearchOptions = t, this._state.shouldUpdateHighlighting(e, t) && this._highlightAllMatches(e, t);
    let s = this._findPreviousAndSelect(e, t, r);
    return this._fireResults(t), this._state.cachedSearchTerm = e, this._onAfterSearch.fire(), s;
  }
  _fireResults(e) {
    this._resultTracker.fireResultsChanged(!!(e == null ? void 0 : e.decorations));
  }
  _findPreviousAndSelect(e, t, r) {
    if (!this._terminal || !this._engine) return false;
    if (!this._state.isValidSearchTerm(e)) return this._terminal.clearSelection(), this.clearDecorations(), false;
    let s = this._engine.findPreviousWithSelection(e, t, this._state.cachedSearchTerm);
    return this._selectResult(s, t == null ? void 0 : t.decorations, r == null ? void 0 : r.noScroll);
  }
  _selectResult(e, t, r) {
    if (!this._terminal || !this._decorationManager) return false;
    if (this._resultTracker.clearSelectedDecoration(), !e) return this._terminal.clearSelection(), false;
    if (this._terminal.select(e.col, e.row, e.size), t) {
      let s = this._decorationManager.createActiveDecoration(e, t);
      s && (this._resultTracker.selectedDecoration = s);
    }
    if (!r && (e.row >= this._terminal.buffer.active.viewportY + this._terminal.rows || e.row < this._terminal.buffer.active.viewportY)) {
      let s = e.row - this._terminal.buffer.active.viewportY;
      s -= Math.floor(this._terminal.rows / 2), this._terminal.scrollLines(s);
    }
    return true;
  }
};
export {
  A as SearchAddon
};
/*! Bundled license information:

@xterm/addon-search/lib/addon-search.mjs:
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
//# sourceMappingURL=@xterm_addon-search.js.map
