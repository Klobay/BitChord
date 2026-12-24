(() => {
  const SONGS = [
    ["weeknd", "Blinding Lights", "The Weeknd", "Blinding Lights", 202],
    ["dua", "Levitating", "Dua Lipa", "Future Nostalgia", 204],
    ["sabrina", "Espresso", "Sabrina Carpenter", "Short n' Sweet", 176],
    ["coldplay", "Yellow", "Coldplay", "Parachutes", 267],
    ["taylor", "Cruel Summer", "Taylor Swift", "Lover", 179],
    ["tame", "The Less I Know The Better", "Tame Impala", "Currents", 217],
    ["bunny", "DtMF", "Bad Bunny", "DeBÍ TiRAR MáS FOToS", 238],
    ["billie", "BIRDS OF A FEATHER", "Billie Eilish", "HIT ME HARD AND SOFT", 211],
    ["daft", "Get Lucky", "Daft Punk", "Random Access Memories", 370],
    ["harry", "As It Was", "Harry Styles", "Harry's House", 168],
    ["kendrick", "luther", "Kendrick Lamar, SZA", "GNX", 178],
    ["arctic", "Do I Wanna Know?", "Arctic Monkeys", "AM", 273],
  ].map(([id, title, artist, album, long]) => ({ id, title, artist, album, long, cover: `assets/covers/${id}.webp`, blur: `assets/blur/${id}.jpg` }));

  const $ = (q) => document.querySelector(q), $$ = (q) => [...document.querySelectorAll(q)];
  const win = $("#win"), page = $("#page"), player = $("#player"), edge = $("#edge"), seek = $("#seek"), vol = $("#vol");
  const calm = matchMedia("(prefers-reduced-motion: reduce)");
  const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;
  const el = (tag, props = {}, ...kids) => { const n = Object.assign(document.createElement(tag), props); n.append(...kids); return n; };
  const icon = (id) => { const s = document.createElementNS("http://www.w3.org/2000/svg", "svg"), u = document.createElementNS("http://www.w3.org/2000/svg", "use"); u.setAttribute("href", "#i-" + id); s.append(u); return s; };
  document.documentElement.classList.add("js");

  let now = 0, at = 0, playing = false, tab = "home", query = "";
  const liked = new Set();

  // The song
  function swap(box, url) {
    const [a, b] = $(box).children, next = a.classList.contains("on") ? b : a, old = next === a ? b : a;
    next.style.backgroundImage = `url(${url})`; next.classList.add("on"); old.classList.remove("on");
  }
  function place() {
    const { long } = SONGS[now];
    seek.value = Math.floor(at); seek.style.setProperty("--p", `${(at / long) * 100}%`);
    seek.setAttribute("aria-valuetext", `${clock(at)} of ${clock(long)}`);
    $("#now").textContent = clock(at); $("#togo").textContent = "-" + clock(long - Math.floor(at));
    $("[data-fill]").style.setProperty("--at", at / long);
  }
  function state() {
    $$("[data-act=toggle]").forEach((b) => { b.setAttribute("aria-label", playing ? "Pause" : "Play"); b.querySelector("use").setAttribute("href", playing ? "#i-pause" : "#i-play"); });
    $$("[data-song]").forEach((b) => b.classList.toggle("on", +b.dataset.song === now));
    const on = liked.has(now);
    $("#fav").setAttribute("aria-pressed", on);
  }
  function load(i, go = true) {
    now = (i + SONGS.length) % SONGS.length; at = 0; playing = go;
    const s = SONGS[now];
    $$("[data-cover]").forEach((n) => { n.src = s.cover; });
    $$("[data-title]").forEach((n) => { n.textContent = s.title; });
    $$("[data-artist]").forEach((n) => { n.textContent = s.artist; });
    $$("[data-album]").forEach((n) => { n.textContent = s.album; });
    seek.max = s.long;
    swap(".hero .glow", s.blur); swap(".back", s.blur); place(); state();
  }
  let last = performance.now();
  setInterval(() => {
    const t = performance.now(), d = (t - last) / 1000; last = t;
    if (!playing || document.hidden) return;
    at += d; if (at >= SONGS[now].long) load(now + 1); else place();
  }, 250);
  const acts = { prev: () => (at > 10 ? ((at = 0), place()) : load(now - 1, playing)), next: () => load(now + 1, playing), toggle: () => { playing = !playing; state(); } };
  $$("[data-act]").forEach((b) => b.addEventListener("click", acts[b.dataset.act]));
  seek.addEventListener("input", () => { at = Math.min(+seek.value, SONGS[now].long - 0.5); place(); });
  const loud = () => vol.style.setProperty("--p", vol.value + "%");
  vol.addEventListener("input", loud); loud();
  $("#fav").addEventListener("click", () => { liked.has(now) ? liked.delete(now) : liked.add(now); state(); if (tab === "library") draw(); });

  // The player rises over the page
  const under = [$(".bar"), page, $(".dock")];
  function open(on, focus = true) {
    win.classList.toggle("open", on);
    under.forEach((n) => { n.inert = on; }); player.inert = !on;
    if (focus) (on ? $("#close") : $("#open")).focus({ preventScroll: true });
  }
  $("#open").addEventListener("click", () => open(true));
  $("#close").addEventListener("click", () => open(false));
  win.addEventListener("keydown", (e) => { if (e.key === "Escape" && win.classList.contains("open")) open(false); });

  // The pages
  const pick = (i) => { const b = el("button", { type: "button" }); b.dataset.song = i; b.addEventListener("click", () => load(i)); return b; };
  const words = (s) => [el("b", { textContent: s.title }), el("small", { textContent: s.artist })];
  function rows(list) {
    const box = el("div", { className: "rows" });
    list.forEach((i) => { const s = SONGS[i], b = pick(i); b.append(el("img", { src: s.cover, alt: "" }), el("span", {}, ...words(s)), el("time", { textContent: clock(s.long) })); box.append(b); });
    return box;
  }
  function draw() {
    $$("[data-tab]").forEach((b) => b.setAttribute("aria-pressed", b.dataset.tab === tab));
    page.replaceChildren(); page.scrollTop = 0;
    if (tab === "home") {
      const grid = el("div", { className: "grid" });
      SONGS.forEach((s, i) => { const b = pick(i); b.append(el("img", { src: s.cover, alt: "" }), ...words(s)); grid.append(b); });
      page.append(el("h3", { textContent: "Top picks" }), grid);
    } else if (tab === "library") {
      page.append(el("h3", { textContent: "Library" }), liked.size ? rows([...liked]) : el("p", { className: "none", textContent: "Nothing here yet. Open a song and press the star." }));
    } else {
      const box = el("input", { type: "search", placeholder: "Artists and songs", value: query }), out = el("div");
      box.setAttribute("aria-label", "Search the demo's songs");
      const show = () => {
        query = box.value; const q = query.trim().toLowerCase();
        const hit = SONGS.map((_, i) => i).filter((i) => `${SONGS[i].title} ${SONGS[i].artist} ${SONGS[i].album}`.toLowerCase().includes(q));
        out.replaceChildren(hit.length ? rows(hit) : el("p", { className: "none", textContent: "This demo only knows twelve songs. The app searches all of YouTube Music." })); state();
      };
      box.addEventListener("input", show); page.append(box, out); show(); box.focus({ preventScroll: true });
    }
    state();
  }
  $$("[data-tab]").forEach((b) => b.addEventListener("click", () => { tab = b.dataset.tab; draw(); }));

  // The window's width
  const MIN = 350, MAX = 960, full = () => Math.min(MAX, $(".stage").clientWidth);
  let asked = MAX; // what was chosen, whatever fits just now
  function width(w) {
    asked = w; w = Math.round(Math.max(MIN, Math.min(full(), w))); win.style.setProperty("--w", w + "px");
    edge.setAttribute("aria-valuemin", MIN); edge.setAttribute("aria-valuemax", full()); edge.setAttribute("aria-valuenow", w);
    edge.setAttribute("aria-valuetext", w <= 640 ? "Phone layout" : "Desktop layout");
    $$("[data-size]").forEach((b) => b.setAttribute("aria-pressed", (b.dataset.size === "phone") === (w <= 640)));
  }
  let from = null;
  edge.addEventListener("pointerdown", (e) => { from = [e.clientX, win.offsetWidth]; edge.setPointerCapture(e.pointerId); win.classList.remove("ease"); edge.classList.add("on"); });
  edge.addEventListener("pointermove", (e) => { if (from) width(from[1] + (e.clientX - from[0]) * 2); }); // it is centred, so both edges move
  ["pointerup", "pointercancel", "lostpointercapture"].forEach((n) => edge.addEventListener(n, () => { from = null; edge.classList.remove("on"); }));
  edge.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: -40, ArrowRight: 40, ArrowDown: -40, ArrowUp: 40, Home: -9999, End: 9999 }[e.key];
    if (step) { e.preventDefault(); win.classList.add("ease"); width(+edge.getAttribute("aria-valuenow") + step); }
  });
  $$("[data-size]").forEach((b) => b.addEventListener("click", () => { win.classList.add("ease"); width(b.dataset.size === "phone" ? MIN : MAX); }));
  let wide = innerWidth;
  addEventListener("resize", () => { if (innerWidth !== wide) { wide = innerWidth; win.classList.remove("ease"); width(asked); } });

  // The shelf
  SONGS.forEach((s, i) => {
    const b = el("button", { type: "button" }); b.dataset.song = i;
    b.append(el("span", { className: "pic" }, el("img", { src: s.cover, alt: "", loading: "lazy", width: 208, height: 208 }), icon("play")), ...words(s));
    b.addEventListener("click", () => { load(i); open(true, false); win.scrollIntoView({ block: "center", behavior: calm.matches ? "auto" : "smooth" }); });
    $("#shelf").append(el("li", {}, b));
  });
  $$("[data-for]").forEach((box) => {
    const row = document.getElementById(box.dataset.for), [back, on] = box.children;
    const move = (d) => row.scrollBy({ left: d * Math.max(300, row.clientWidth * 0.7), behavior: calm.matches ? "auto" : "smooth" });
    const ends = () => { back.disabled = row.scrollLeft < 4; on.disabled = row.scrollLeft + row.clientWidth > row.scrollWidth - 4; };
    back.addEventListener("click", () => move(-1)); on.addEventListener("click", () => move(1));
    row.addEventListener("scroll", ends, { passive: true }); addEventListener("resize", ends); ends();
  });

  // The screenshots
  const SAY = {
    player: ["The cover on the left, the controls on the right, over the cover's own colours.", "The full player in BitChord for Windows"],
    album: ["An album beside its songs, with the song you are playing along the bottom.", "An album page in BitChord for Windows"],
    explore: ["Moods and genres, with every tab in one bar across the top.", "The Explore page in BitChord for Windows"],
  };
  const shot = $("#shot");
  $$("[data-shot]").forEach((b) => b.addEventListener("click", async () => {
    const k = b.dataset.shot; $$("[data-shot]").forEach((x) => x.setAttribute("aria-pressed", x === b));
    const pic = new Image(); pic.src = `assets/screen-${k}.webp`; shot.classList.add("off");
    await Promise.all([pic.decode().catch(() => {}), new Promise((r) => setTimeout(r, 200))]);
    if (b.getAttribute("aria-pressed") !== "true") return;
    shot.src = pic.src; shot.alt = SAY[k][1]; $("#say").textContent = SAY[k][0]; shot.classList.remove("off");
  }));

  // The newest release, straight from GitHub. The links work without it.
  fetch("https://api.github.com/repos/Klobay/BitChord/releases/latest").then((r) => (r.ok ? r.json() : Promise.reject())).then((r) => {
    const file = r.assets.find((a) => /setup\.exe$/i.test(a.name)); if (!file) return;
    $$("[data-dl]").forEach((a) => { a.href = file.browser_download_url; });
    $$("[data-ver]").forEach((n) => { n.textContent = r.tag_name; });
    $("[data-mb]").textContent = (file.size / 1e6).toFixed(1) + " MB";
  }).catch(() => {});

  // Scrolling
  const read = () => document.documentElement.style.setProperty("--read", scrollY / Math.max(1, document.documentElement.scrollHeight - innerHeight));
  addEventListener("scroll", read, { passive: true }); read();
  const seen = new IntersectionObserver((all) => all.forEach((e) => { if (e.isIntersecting) { e.target.classList.add("in"); seen.unobserve(e.target); } }), { rootMargin: "0px 0px -8% 0px" });
  $$("[data-in]").forEach((n) => seen.observe(n));

  load(0, false); draw(); open(true, false); width(MAX);
})();
