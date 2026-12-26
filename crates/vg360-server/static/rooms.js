// The Rooms page: polls /api/rooms once a second. Text only (textContent), never innerHTML: names come from
// outside the server.
(() => {
  const root = document.getElementById("rooms");
  const op = root.dataset.operator === "1";
  const SVG = "http://www.w3.org/2000/svg";
  const TONE = { active: "ok", missing: "bad", unseen: "warn" };
  const el = (tag, cls, text) => {
    const e = document.createElement(tag);
    if (cls) e.className = cls;
    if (text != null) e.textContent = text;
    return e;
  };
  const svg = (tag, at, text) => {
    const e = document.createElementNS(SVG, tag);
    for (const k in at) e.setAttribute(k, at[k]);
    if (text != null) e.textContent = text;
    return e;
  };
  const time = (t) => new Date(t * 1000).toLocaleTimeString();
  const who = (p) => {
    if (p.name) return p.name;
    const all = p.maybe.concat(p.maybe_other ? ["unknown"] : []);
    return all.join(" or ");
  };
  const CHECKS = {
    "entry-not-on-radar": (c) => `${c.extra} more went in than the radars see: the count may be too low`,
    "entry-not-on-camera": (c) => `${c.extra} new inside whom the camera did not see go in`,
    "more-people-than-badges": (c) => `${c.people} went in, ${c.badges} badge(s) read`,
    "exit-not-on-camera": (c) => `person ${c.people.join(", ")} gone from the radars, ` +
      (c.camera_worked ? "but the camera did not see them leave: look near the door" : "camera not working: look near the door"),
    "exit-not-on-radar": (c) => `${c.extra} more came out than the radars noticed`,
  };

  function map(r) {
    const s = svg("svg", { viewBox: `-0.4 -0.4 ${r.width + 0.8} ${r.depth + 0.8}`, style: "width:100%;max-height:420px", role: "img", "aria-label": `Plan of ${r.name}` });
    s.append(svg("rect", { x: 0, y: 0, width: r.width, height: r.depth, fill: "none", stroke: "currentColor", "stroke-width": 0.05, opacity: 0.5 }));
    const y = (v) => r.depth - v;
    for (const d of r.doors) s.append(svg("circle", { cx: d.x, cy: y(d.y), r: 0.25, fill: "currentColor", opacity: 0.3 }));
    for (const p of r.now.people) {
      s.append(svg("circle", { cx: p.x, cy: y(p.y), r: 0.18, fill: `var(--${TONE[p.status]})` }));
      s.append(svg("text", { x: p.x + 0.25, y: y(p.y) + 0.1, "font-size": 0.32, fill: "currentColor" }, `${p.id}${p.name ? " " + p.name : ""}`));
    }
    return s;
  }

  async function act(room, id, body) {
    const r = await fetch(`/api/rooms/${encodeURIComponent(room)}/people/${id}`, {
      method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body),
    });
    if (!r.ok) window.alert((await r.json().catch(() => ({}))).error?.message || "refused");
    poll();
  }

  function table(r) {
    const t = el("table");
    const head = el("tr");
    for (const h of ["id", "who", "state", "came in", op ? "" : null]) if (h != null) head.append(el("th", "", h));
    t.append(head);
    for (const p of r.now.people) {
      const row = el("tr");
      row.append(el("td", "", p.id));
      const w = el("td");
      w.append(el(p.name ? "b" : "span", "", who(p)));
      row.append(w);
      const st = el("td");
      st.append(el("span", `pill ${TONE[p.status]}`, p.status === "active" ? "seen now" : `${p.status} ${Math.round(p.age_s)} s`));
      row.append(st);
      const c = r.now.came_in[p.id];
      row.append(el("td", "", c ? `${time(c.t)}${c.track ? " · " + c.track : ""}` : ""));
      if (op) {
        const b = el("td");
        const name = el("button", "", "Set name");
        name.onclick = () => { const n = window.prompt(`Who is person ${p.id}? Only if you have checked.`); if (n) act(r.name, p.id, { name: n }); };
        b.append(name);
        if (p.status !== "active") {
          const left = el("button", "", "Has left");
          left.onclick = () => window.confirm(`Take person ${p.id} off the list? Only if you know they have left.`) && act(r.name, p.id, { left: true });
          b.append(left);
        }
        row.append(b);
      }
      t.append(row);
    }
    return t;
  }

  function show(rooms) {
    root.replaceChildren(...rooms.map((r) => {
      const c = el("section", "card");
      const h = el("h3", "", `${r.name} · ${r.now.occupancy} inside `);
      if (!r.now.valid) h.append(el("span", "pill bad", "no radar works: last known state"));
      else for (const n of r.now.radars_down) h.append(el("span", "pill warn", `radar ${n} down`));
      const wide = el("div");
      wide.style.overflowX = "auto";
      wide.append(table(r));
      c.append(h, map(r), wide);
      if (r.now.checks.length) {
        c.append(el("h3", "", "Please check"));
        const l = el("ul");
        for (const k of r.now.checks.slice(-10).reverse()) l.append(el("li", "", `${time(k.t)} · ${k.door}: ${(CHECKS[k.check] || (() => k.check))(k)}`));
        c.append(l);
      }
      return c;
    }));
  }

  async function poll() {
    try {
      const r = await fetch("/api/rooms", { credentials: "same-origin" });
      if (!r.ok) throw new Error(r.status);
      show((await r.json()).rooms);
      root.style.opacity = 1;
    } catch (_) {
      root.style.opacity = 0.4; // stale
    }
  }
  poll();
  setInterval(poll, 1000);
})();
