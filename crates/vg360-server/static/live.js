// VisionGuard360 live console (from dhaneshkk/test_clifford, Apache-2.0): subscribes to /api/live/events
// (server-sent events) and updates each camera tile (latest JPEG + detection overlay) and the live alert
// feed. No framework. muti-modal additions: fire/smoke tiles, forklifts, fused PPE, guard label.
(() => {
  const st = document.getElementById("live-state");
  const feed = document.getElementById("live-alerts");
  const esc = (s) => String(s ?? "").replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
  const tiles = {};
  document.querySelectorAll("[data-cam]").forEach((el) => (tiles[el.dataset.cam] = el));

  // calibration health: pill + (when NEEDS_ASSISTANCE) detail and next step; text only, never innerHTML
  function health(cam, h) {
    if (!h) return;
    document.querySelectorAll("[data-health-cam]").forEach((el) => {
      if (el.dataset.healthCam !== cam) return;
      let pill = el.querySelector("[data-health-pill]");
      if (!pill) { pill = document.createElement("span"); pill.setAttribute("data-health-pill", ""); el.prepend(pill); }
      pill.className = "pill " + (h.health === "OK" ? "ok" : h.health === "AUTO_CORRECTING" ? "warn" : "bad");
      pill.textContent = h.health + (h.reason ? " · " + h.reason : "");
      let note = el.querySelector("[data-health-note]");
      if (h.health === "NEEDS_ASSISTANCE") {
        if (!note) { note = document.createElement("div"); note.className = "note"; note.setAttribute("data-health-note", ""); el.append(note); }
        note.textContent = (h.detail || "") + " Next step: " + (h.next_step || "");
      } else if (note) note.remove();
    });
  }

  // Ship data over the video: the readings that belong to this frame (vg360-nmea). A missing one reads NO DATA.
  const shown = {}; // camera -> when its last frame came
  const p3 = (a) => String(Math.round(a) % 360).padStart(3, "0") + "°";
  const sg = (x, d) => (x < 0 ? "−" : "+") + Math.abs(x).toFixed(d);
  function shipCells(s) {
    const v = (k, f) => (s[k] ? f(s[k].v) : null);
    const u = s.utc_ms == null ? null : new Date(s.utc_ms);
    const mon = "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec".split(" ");
    const pad = (n) => String(n).padStart(2, "0");
    const wind = s.wind === "true"
      ? ["True wind", v("true_wind_speed", (x) => x.toFixed(1) + " kn"), v("true_wind_dir", (x) => p3(x) + " T")]
      : ["Wind on deck", v("rel_wind_speed", (x) => x.toFixed(1) + " kn"),
         v("rel_wind_angle", (x) => (x <= 180 ? p3(x) + " stbd" : p3(360 - x) + " port"))];
    return [
      ["GPS time (UTC)", u && `${pad(u.getUTCDate())} ${mon[u.getUTCMonth()]} ${u.getUTCFullYear()}`,
       u && `${pad(u.getUTCHours())}:${pad(u.getUTCMinutes())}:${pad(u.getUTCSeconds())}`],
      ["Roll / pitch", v("roll", (x) => "R " + sg(x, 1) + "°"), v("pitch", (x) => "P " + sg(x, 1) + "°")],
      ["Yaw / heave", v("yaw", (x) => "Y " + sg(x, 1) + "°"), v("heave", (x) => "H " + sg(x, 2) + " m")],
      wind,
      ["Heading / speed", v("heading", (x) => p3(x) + " T"), v("sog", (x) => x.toFixed(1) + " kn SOG")],
      ["Pressure / air", v("pressure", (x) => x.toFixed(1) + " hPa"), v("air_temp", (x) => x.toFixed(1) + " °C")],
    ];
  }
  const showBox = document.getElementById("ship-show");
  const wanted = () => !showBox || showBox.checked;
  function ship(el, s) {
    const bar = el.querySelector(".ship");
    if (!bar) return;
    bar.hidden = !s || !wanted();
    if (!s) return;
    bar.classList.remove("old");
    const span = (cls, text) => { const e = document.createElement("span"); e.className = cls; e.textContent = text; return e; };
    bar.replaceChildren(...shipCells(s).map(([label, a, b]) => {
      const c = document.createElement("div");
      c.append(span("k", label));
      if (a == null && b == null) c.append(span("nd", "NO DATA"));
      else [a, b].forEach((x) => c.append(x == null ? span("nd", "NO DATA") : span("v", x)));
      return c;
    }));
  }
  if (showBox) {
    try { showBox.checked = localStorage.getItem("vg360-ship") !== "off"; } catch (_) { /* no storage */ }
    showBox.addEventListener("change", () => {
      try { localStorage.setItem("vg360-ship", showBox.checked ? "on" : "off"); } catch (_) { /* no storage */ }
      Object.values(tiles).forEach((el) => { const b = el.querySelector(".ship"); if (b) b.hidden = !showBox.checked || !b.children.length; });
    });
    const list = document.getElementById("ship-links");
    const links = () => fetch("/api/ship").then((r) => r.json()).then((d) => {
      list.replaceChildren(...d.links.map((l) => {
        const li = document.createElement("li");
        li.textContent = `${l.name} (${l.source}): ${l.error ? l.error :
          l.last_sentence_s == null ? "nothing received yet" : `last sentence ${l.last_sentence_s.toFixed(1)} s ago`}` +
          ` · ${l.received} received, ${l.rejected} rejected`;
        if (l.last_rejected) li.title = "last rejected: " + l.last_rejected;
        return li;
      }));
    }).catch(() => { list.textContent = "link status not available"; });
    links();
    setInterval(links, 2000);
  }
  // a picture that stopped keeps its readings, but must not pass for the present
  setInterval(() => {
    for (const [cam, el] of Object.entries(tiles)) {
      const b = el.querySelector(".ship");
      if (b && shown[cam] && performance.now() - shown[cam] > 5000) b.classList.add("old");
    }
  }, 1000);

  function frame(m) {
    if (m.latest && m.health) health(m.latest.camera, m.health);
    const l = m.latest; if (!l) return;
    const el = tiles[l.camera]; if (!el) return;
    const img = el.querySelector("img.lv");
    img.src = `/api/live/${encodeURIComponent(l.camera)}/frame.jpg?t=${l.t}`;
    shown[l.camera] = performance.now();
    ship(el, l.ship);
    const svg = el.querySelector("svg.ov");
    let g = "";
    if (l.ref_box && l.mode !== "Aligned") g += `<polygon class="refbox" points="${l.ref_box.map((p) => p.join(",")).join(" ")}"/>`;
    const sw = Math.max(1.5, svg.viewBox.baseVal.width / 500);
    for (const t of l.tiles || []) {
      const [x1, y1, x2, y2] = t.box;
      g += `<rect class="tile ${esc(t.cls)} ${esc(t.state)}" x="${x1}" y="${y1}" width="${x2 - x1}" height="${y2 - y1}"/>`;
    }
    for (const p of l.people) {
      const [x1, y1, x2, y2] = p.box;
      const person = !p.cls || p.cls === "Person";
      const cls = !person ? "pb fork" : p.down ? "pb down" : (p.inside && p.inside.length ? "pb in" :
                  (p.fused === "no" || (p.fused == null && p.helmet != null && p.helmet < 0.5) ? "pb noppe" : "pb"));
      const ppe = person && p.fused ? `helmet ${p.fused}` + (p.vest ? ` · vest ${p.vest}` : "") :
                  (person && p.helmet != null ? `helmet ${(p.helmet * 100).toFixed(0)}%` : "");
      const tag = [p.track != null ? `${p.track}` : "", p.down ? "DOWN" : "", (p.inside || []).join(" "), ppe,
                   p.deck_m ? `(${p.deck_m[0].toFixed(1)}, ${p.deck_m[1].toFixed(1)}) m` : ""].filter(Boolean).join(" · ");
      g += `<rect class="${cls}" style="stroke-width:${sw}" x="${x1}" y="${y1}" width="${x2 - x1}" height="${y2 - y1}"/><text class="pt" style="font-size:${sw * 7}px" x="${x1}" y="${Math.max(14, y1 - 5)}">${esc(tag)}</text>`;
    }
    svg.innerHTML = g;
    el.querySelector(".stat").textContent =
      `${m.fps.toFixed(1)} fps · ${l.ms.toFixed(0)} ms · ${l.people.length} tracked${l.mode ? " · " + l.mode : ""}${l.status !== "Ok" ? " · guard " + (l.guard_label || l.status) : ""}` +
      (l.calibrating ? " · capturing guard reference" : "") + (l.height_m != null ? ` · h ${l.height_m.toFixed(1)} m` : "") +
      ((l.guidance || []).length ? " · " + l.guidance.join(" · ") : "");
  }

  function alert(a) {
    if (!feed) return;
    const li = document.createElement("li");
    li.className = a.armed ? "armed" : "shadow";
    li.innerHTML = `<span class="t">${a.t.toFixed(1)}s</span><span class="chip r">${esc(a.rule)}</span>` +
      `<span class="who">${esc(a.camera)} ${esc(a.track)} — ${esc(a.kind)} ${esc(a.alert)}</span>` +
      `<span class="pill ${a.armed ? "bad" : "warn"}">${a.armed ? "armed" : "shadow"}</span>` +
      (a.incident && a.snapshot_sha256 ? `<span class="snap"><a href="/api/evidence/${encodeURIComponent(a.incident)}/snapshot.jpg" target="_blank">snapshot</a> <code>${esc(a.snapshot_sha256.slice(0, 10))}</code></span>` : "");
    feed.prepend(li);
    while (feed.children.length > 40) feed.lastChild.remove();
  }

  const es = new EventSource("/api/live/events");
  es.addEventListener("hello", (e) => {
    const s = JSON.parse(e.data);
    if (st) { st.textContent = s.cameras.length ? "streaming" : "idle"; st.className = "pill " + (s.cameras.length ? "ok" : "warn"); }
    if (feed) { feed.innerHTML = ""; s.alerts.slice().reverse().forEach(alert); }
    s.cameras.forEach((c) => { health(c.id, c.health); if (c.latest) frame(c); });
  });
  es.addEventListener("frame", (e) => frame(JSON.parse(e.data)));
  es.addEventListener("alert", (e) => alert(JSON.parse(e.data)));
  es.onerror = () => { if (st) { st.textContent = "reconnecting…"; st.className = "pill warn"; } };

  const form = document.getElementById("signals");
  if (form) form.addEventListener("change", () => {
    const active = form.elements["pipe-handling"].checked ? ["pipe-handling"] : [];
    fetch("/api/signals", { method: "POST", headers: { "content-type": "application/json" },
      body: JSON.stringify({ suspended_load: form.elements["suspended_load"].checked, active }) });
  });
})();
