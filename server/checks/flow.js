/* Exercise real user flows in the running app and assert on what happens. */
const PORT = 9333;
const sleep = ms => new Promise(r => setTimeout(r, ms));

async function main() {
  const list = await (await fetch(`http://127.0.0.1:${PORT}/json/list`)).json();
  const page = list.find(t => t.type === "page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  let id = 0; const pending = new Map();
  ws.onmessage = e => { const m = JSON.parse(e.data);
    if (pending.has(m.id)) { pending.get(m.id)(m.result); pending.delete(m.id); } };
  await new Promise(r => (ws.onopen = r));
  const send = (method, params = {}) => new Promise(res => {
    const n = ++id; pending.set(n, res);
    ws.send(JSON.stringify({ id: n, method, params })); });
  const evalJs = async expr => {
    const r = await send("Runtime.evaluate",
      { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) return { error: r.exceptionDetails.exception?.description
      || r.exceptionDetails.text };
    return r.result.value;
  };

  await send("Page.enable");
  await send("Page.navigate", { url: process.argv[2] });
  await sleep(4000);

  let fails = 0;
  const check = (name, ok, detail = "") => {
    console.log(`${ok ? "  ok  " : "  FAIL"}  ${name}${detail ? "  -> " + detail : ""}`);
    if (!ok) fails++;
  };

  // --- its own fixture ---------------------------------------------------
  // A two-page CV whose third job is Initech and whose publications land on
  // page two, six applications, and one cover letter, all made through the
  // app's own API so the check needs nothing prepared beforehand.
  const bullets = n => Array.from({ length: n }, (_, k) =>
    `          - Shipped improvement number ${k + 1} to the platform, measured and written up for the team`).join("\n");
  const job = (co, pos, y) => `      - company: ${co}
        position: ${pos}
        start_date: ${y}-01
        end_date: ${y + 2}-12
        location: Paris, France
        highlights:
${bullets(9)}`;
  const fixture = `cv:
  name: Flow Check
  location: Lyon, France
  email: flow@example.com
  sections:
    summary:
      - A CV long enough to need two pages, for the flow check.
    experience:
${job("Acme", "Platform Engineer", 2020)}
${job("Globex", "Backend Engineer", 2017)}
${job("Initech", "Software Engineer", 2014)}
${job("Hooli", "Intern", 2012)}
    publications:
      - title: Boring deploys at scale
        authors:
          - Flow Check
        date: 2019-05
design:
  theme: classic
`;
  let r = await evalJs(`(async () => {
    const wait = ms => new Promise(r => setTimeout(r, ms));
    for (const [company, title, status] of [["Mistral AI","Applied ML Engineer","interviewing"],
        ["Datadog","Senior Backend Engineer","applied"],["Doctolib","Staff Engineer","pending"],
        ["Qonto","Engineering Manager","rejected"],["Alan","Full-stack Engineer","offer"],
        ["Hugging Face","ML Infra Engineer","applied"]])
      await post("/api/jobs", {company, title, status});
    await post("/api/save", {path: "profile/hard.yaml", yaml: ${JSON.stringify(fixture)}});
    await loadJobs(true);
    await post("/api/letter/new", {job_id: S.jobs.find(j => j.company === "Qonto").id});
    const st = await api("/api/state"); S.state = st; renderDocs(st.documents);
    await loadJobs(true);
    /* The editor opens on the tab it was last left on, which is a
       preference shared by every workspace: start from the page. */
    await openDoc("profile/hard.yaml");
    if (S.tab !== "page") $('#edtabs [data-tab="page"]').click();
    for (let i = 0; i < 40 && !document.querySelector(".hit"); i++) await wait(250);
    return {path: S.path, hits: document.querySelectorAll(".hit").length};
  })()`);
  check("the fixture opens in the editor", r && r.path === "profile/hard.yaml" && r.hits > 0,
    r.err || r.error || `${r.path} · ${r.hits} blocks`);

  // --- clicking a block on the page moves the selection -------------------
  r = await evalJs(`(() => {
    const hits=[...document.querySelectorAll(".hit")];
    const target=hits.find(h=>h.dataset.k==="entry"&&h.dataset.name==="experience"&&h.dataset.i==="2");
    if(!target) return {err:"no experience[2] band"};
    target.click();
    return {sel:JSON.stringify(S.sel), insp:document.querySelector("#insp-title").textContent,
            outlineSel:document.querySelector(".okid.sel")?.textContent||null,
            marked:document.querySelectorAll(".hit.sel").length};
  })()`);
  check("click a page block selects that entry",
    r && r.sel === '{"kind":"entry","name":"experience","i":2}', r.sel || r.err);
  check("inspector follows the page click", r && /Initech/.test(r.insp || ""), r.insp);
  check("outline row follows the page click", r && /Initech/.test(r.outlineSel || ""), r.outlineSel);
  check("exactly one band is marked selected", r && r.marked === 1, String(r.marked));

  // --- selecting elsewhere marks the page --------------------------------
  r = await evalJs(`(async () => {
    select({kind:"entry",name:"publications",i:0});
    for (let i = 0; i < 20 && !document.querySelector(".hit.sel"); i++)
      await new Promise(r => setTimeout(r, 150));
    return {page:S.page, marked:[...document.querySelectorAll(".hit.sel")].map(h=>h.dataset.name+" "+h.title)};
  })()`);
  check("selecting an entry on page 2 flips the page", r && r.page === 1, "page index " + r.page);
  check("that entry's band is marked on page 2",
    r && r.marked.length === 1 && /^publications/.test(r.marked[0]), JSON.stringify(r.marked));

  // --- the link sheet ----------------------------------------------------
  r = await evalJs(`(() => {
    linkJobSheet();
    const opts=[...document.querySelectorAll("#lj-job option")].map(o=>o.textContent);
    return {open:!document.querySelector("#sheet").hidden, opts};
  })()`);
  check("Link… offers applications with no CV yet",
    r && r.open && r.opts.length > 0, `${r.opts.length} offered`);

  r = await evalJs(`(async () => {
    const sel=document.querySelector("#lj-job");
    const chosenId=sel.value;                 // whichever the sheet actually offers first
    document.querySelector("#lj-ok").click();
    await new Promise(r=>setTimeout(r,1500));
    const j=S.jobs.find(x=>x.id===chosenId);
    return {cv:j&&j.cv_path, company:j&&j.company,
            sheetClosed:document.querySelector("#sheet").hidden,
            tie:!!document.querySelector("#doclist .row .tie")};
  })()`);
  check("linking writes the CV onto that application",
    r && r.cv === "profile/hard.yaml", `${r.company} -> ${r.cv}`);
  check("the sheet closes afterwards", r && r.sheetClosed === true);
  check("the rail shows a tie on linked documents", r && r.tie === true);

  // --- unlink ------------------------------------------------------------
  r = await evalJs(`(async () => {
    const linked=S.jobs.find(x=>x.cv_path==="profile/hard.yaml");
    linkJobSheet();
    const b=document.querySelector("#lj-unlink");
    if(!b) return {err:"no Unlink in the link sheet"};
    b.click();
    await new Promise(r=>setTimeout(r,1500));
    const j=S.jobs.find(x=>x.id===(linked&&linked.id));
    return {cv:j&&j.cv_path};
  })()`);
  check("Unlink clears it again", r && !r.cv, r.err || String(r.cv));

  // --- documents rail grouping -------------------------------------------
  r = await evalJs(`(() => ({
    groups:[...document.querySelectorAll("#doclist .rail-sub")].map(e=>e.textContent),
    rows:[...document.querySelectorAll("#doclist .row .lbl")].map(e=>e.textContent)
  }))()`);
  check("rail is grouped by kind",
    r && JSON.stringify(r.groups) === '["CVs","Cover letters"]', JSON.stringify(r.groups));
  check("letters are no longer prefixed in the label",
    r && !r.rows.some(x => /^Letter /.test(x)), JSON.stringify(r.rows));

  /* Search: Ctrl K, a few letters of a company, Enter, and its application is open. */
  r = await evalJs(`(async () => {
    closeSheet(); setView("jobs"); closePeek();
    /* A fresh workspace opens on the welcome, and search stays out of its way. */
    if (onbOpen()) obClose();
    document.dispatchEvent(new KeyboardEvent("keydown",{key:"k",ctrlKey:true,bubbles:true}));
    const open = !document.querySelector("#pal").hidden;
    const i = document.querySelector("#pal-in"); i.value = "qont";
    i.dispatchEvent(new Event("input",{bubbles:true}));
    await new Promise(r => setTimeout(r, 400));
    const first = (document.querySelector("#pal-list .pal-it b")||{}).textContent;
    i.dispatchEvent(new KeyboardEvent("keydown",{key:"Enter",bubbles:true}));
    await new Promise(r => setTimeout(r, 400));
    const j = S.jobs.find(x => x.id === S.jsel);
    return {open, first, closed: document.querySelector("#pal").hidden, company: j && j.company};
  })()`);
  check("Ctrl K opens search, and Enter opens what it found",
    r && r.open && /Qonto/.test(r.first || "") && r.closed && r.company === "Qonto", JSON.stringify(r));

  /* Changes: a copy of the CV with one job retitled and another taken out
     says exactly that beside the page, numbered on the page, and Undo puts
     back what the base says. */
  r = await evalJs(`(async () => {
    const wait = ms => new Promise(r => setTimeout(r, ms));
    await post("/api/new", {name: "hard-tailored", from: "profile/hard.yaml"});
    await post("/api/save", {path: "profile/hard-tailored.yaml",
      patches: [{path: ["cv","sections","experience",2,"position"], value: "Staff Software Engineer"}],
      ops: [{op: "remove_entry", section: "experience", at: 3}]});
    const st = await api("/api/state"); S.state = st; renderDocs(st.documents);
    await openDoc("profile/hard-tailored.yaml");
    for (let i = 0; i < 40 && $("#tab-diff-n").textContent !== "2"; i++) await wait(250);
    const tab = {shown: !$("#tab-diff").hidden, n: $("#tab-diff-n").textContent};
    $("#tab-diff").click();
    for (let i = 0; i < 40 && !document.querySelector("#pane-page .pgchg"); i++) await wait(250);
    const cards = [...document.querySelectorAll("#pane-diff .dfc")];
    const band = document.querySelector('#pane-page .hit.dfchg[data-name="experience"][data-i="2"]');
    const removed = cards.find(c => c.dataset.tag === "del");
    return {tab, labels: cards.map(c => c.querySelector(".rvh b").textContent),
      words: (cards[0] && cards[0].querySelector(".rvx ins.rvi") || {}).textContent,
      badges: document.querySelectorAll("#pane-page .pgchg").length,
      tint: band ? getComputedStyle(band).backgroundColor : null,
      removedOnPage: !!(removed && removed.dataset.go)};
  })()`);
  check("a copy of the base gets a Changes tab with how many there are",
    r && r.tab && r.tab.shown && r.tab.n === "2", JSON.stringify(r && r.tab));
  check("each change is a card, by what happened to it",
    r && JSON.stringify(r.labels) === '["Changed","Removed"]', JSON.stringify(r && r.labels));
  check("the words put in are marked", r && /Staff/.test(r.words || ""), r && r.words);
  check("the changed block is tinted and numbered on the page",
    r && r.badges === 1 && r.tint && r.tint !== "rgba(0, 0, 0, 0)" && !r.removedOnPage,
    JSON.stringify(r));

  r = await evalJs(`(async () => {
    const wait = ms => new Promise(r => setTimeout(r, ms));
    const card = [...document.querySelectorAll("#pane-diff .dfc")].find(c => c.dataset.tag !== "del");
    card.querySelector('[data-df="revert"]').click();
    for (let i = 0; i < 60 && $("#tab-diff-n").textContent !== "1"; i++) await wait(250);
    const yaml = $("#yaml").value;
    const left = document.querySelectorAll("#pane-diff .dfc").length;
    $('#edtabs [data-tab="page"]').click();
    await wait(300);
    return {base: /position: Software Engineer/.test(yaml), still: /Staff Software/.test(yaml),
      hooliGone: !/Hooli/.test(yaml), left, n: $("#tab-diff-n").textContent,
      marksOff: !document.querySelector("#pane-page .pgchg")};
  })()`);
  check("Undo puts back what the base says, and only that",
    r && r.base && !r.still && r.hooliGone && r.left === 1 && r.n === "1", JSON.stringify(r));
  check("the numbers leave the page with the tab", r && r.marksOff);

  /* Undo pressed while the tab is still asking: the answer lands as the CV is
     being opened again, and used to throw you out of the tab. */
  r = await evalJs(`(async () => {
    const wait = ms => new Promise(r => setTimeout(r, ms));
    const real = window.fetch; let first = true;
    window.fetch = async (u, o) => {
      const at = String(u && u.url || u), r = await real(u, o);
      if (at.includes("/api/basediff?") && first) { first = false; await wait(700) }
      if (at.includes("/api/doc?")) await wait(1200);
      return r;
    };
    $("#tab-diff").click(); await wait(50);
    document.querySelector('#pane-diff [data-df="revert"]').click();
    for (let i = 0; i < 40 && $("#tab-diff-n").textContent !== ""; i++) await wait(250);
    await wait(300);
    window.fetch = real;
    const tab = S.tab, left = document.querySelectorAll("#pane-diff .dfc").length;
    $('#edtabs [data-tab="page"]').click();
    return {tab, left};
  })()`);
  check("Undo keeps you in the tab, however slow the answers",
    r && r.tab === "diff" && r.left === 0, JSON.stringify(r));

  /* The contact icons go with the CV to another theme: Timeline's own
     default is none, and switching to it used to take them away. */
  r = await evalJs(`(async () => {
    const wait = ms => new Promise(r => setTimeout(r, ms));
    const icons = () => { const row = dzRow(["header","connections","show_icons"]); return row ? rowValue(row) : null };
    $("#btn-design").click();
    for (let i = 0; i < 40 && !dzRow(["header","connections","show_icons"]); i++) await wait(250);
    const before = icons();
    await pickTheme("timeline");
    const kept = icons();
    await save();
    const yaml = $("#yaml").value;
    const row = dzRow(["header","connections","show_icons"]);
    row.querySelector("[data-d]").click();
    await pickTheme("vivid");
    const off = icons();
    closeOverlays();
    return {before, kept, off, theme: /theme: timeline/.test(yaml), saved: /show_icons: true/.test(yaml)};
  })()`);
  check("icons shown before a theme switch are shown after it, and saved",
    r && r.before === true && r.kept === true && r.theme && r.saved, JSON.stringify(r));
  check("and icons turned off stay off in the next theme, whose default is on",
    r && r.off === false, JSON.stringify(r));

  console.log(fails ? `\n${fails} failure(s)` : "\nall flows pass");
  ws.close(); process.exit(fails ? 1 : 0);
}
main();
