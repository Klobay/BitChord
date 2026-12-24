var __any = (function() {
    function f() {}
    var p = new Proxy(f, {
        get: function(t, k) {
            if (k === Symbol.toPrimitive || k === 'toString') return function() { return '' };
            if (k === Symbol.iterator) return function() { return [][Symbol.iterator]() };
            if (k === 'length') return 0;
            if (k === 'then') return undefined;
            return k === 'prototype' ? t.prototype : p;
        },
        set: function() { return true }, apply: function() { return p }, construct: function() { return p }
    });
    return p;
})();
var window = globalThis, self = window, top = window, parent = window;
['document', 'performance', 'XMLHttpRequest', 'localStorage', 'sessionStorage', 'history', 'screen', 'crypto', 'matchMedia', 'getComputedStyle', 'addEventListener', 'removeEventListener',
 'requestAnimationFrame', 'Element', 'HTMLElement', 'HTMLVideoElement', 'Node', 'Event', 'CustomEvent', 'MutationObserver', 'customElements', 'Intl', 'trustedTypes', 'indexedDB', 'caches',
 'fetch', 'Image', 'Blob', 'TextEncoder', 'TextDecoder', 'AbortController', 'Headers', 'Request', 'Response'].forEach(function(n) { if (typeof window[n] === 'undefined') window[n] = __any });
var location = { href: 'https://www.youtube.com/', protocol: 'https:', host: 'www.youtube.com', hostname: 'www.youtube.com', origin: 'https://www.youtube.com', pathname: '/', search: '', hash: '', toString: function() { return this.href } };
var navigator = { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36', platform: 'Win32', language: 'en', languages: ['en'], vendor: 'Google Inc.', plugins: [], mimeTypes: [], cookieEnabled: true, onLine: true };
var setTimeout = function() { return 1 }, clearTimeout = function() {}, setInterval = setTimeout, clearInterval = clearTimeout;
var console = { log: clearTimeout, warn: clearTimeout, error: clearTimeout, info: clearTimeout };
