// Formulas arrive as LaTeX in .math elements, on page load and in HTMX swaps.
function renderMath(root) {
  for (const el of root.querySelectorAll(".math:not([data-done])")) {
    katex.render(el.textContent, el, { throwOnError: false });
    el.dataset.done = "";
  }
}

function confetti() {
  if (matchMedia("(prefers-reduced-motion: reduce)").matches) return;
  for (let i = 0; i < 60; i++) {
    const piece = document.createElement("i");
    piece.className = "confetti";
    piece.style.cssText = `left:${Math.random() * 100}vw;background:hsl(${Math.random() * 360} 80% 55%)`;
    document.body.append(piece);
    piece
      .animate(
        [{ transform: "none" }, { transform: `translate(${Math.random() * 160 - 80}px, 105vh) rotate(${Math.random() * 1080}deg)` }],
        { duration: 1500 + Math.random() * 1500, easing: "ease-in" },
      )
      .finished.then(() => piece.remove());
  }
}

document.addEventListener("DOMContentLoaded", () => {
  renderMath(document);
  // Marks the section of the site one is in.
  for (const link of document.querySelectorAll(".site-header .nav-link")) {
    const section = link.pathname.startsWith("/admin") ? "/admin" : link.pathname;
    if (location.pathname === section || location.pathname.startsWith(`${section}/`)) link.setAttribute("aria-current", "page");
  }
});

document.addEventListener("htmx:afterSettle", (event) => {
  const root = event.detail.elt;
  renderMath(root);
  const result = root.querySelector("[data-result]");
  // So that screen readers and the keyboard continue at the result.
  result?.focus();
  // Not when the answer did not count.
  if (result?.dataset.result === "correct" && !result.querySelector(".alert-warning")) confetti();
});

document.addEventListener("htmx:responseError", (event) => {
  // Signed out in the meantime: reloading leads to the sign-in page and back.
  if (event.detail.xhr.status === 401) location.reload();
  else alert("Das hat leider nicht geklappt. Bitte versuche es noch einmal.");
});
document.addEventListener("htmx:sendError", () => alert("Keine Verbindung. Bitte versuche es noch einmal."));

// Videos load only after the visitor agreed, once for all of them.
const YOUTUBE_CONSENT = "youtube-consent";

function loadVideos() {
  for (const box of document.querySelectorAll("[data-video]")) {
    const frame = document.createElement("iframe");
    frame.src = `https://www.youtube-nocookie.com/embed/${box.dataset.video}`;
    frame.title = "YouTube-Video";
    frame.loading = "lazy";
    frame.allowFullscreen = true;
    box.replaceChildren(frame);
    delete box.dataset.video;
  }
}

document.addEventListener("DOMContentLoaded", () => {
  if (localStorage.getItem(YOUTUBE_CONSENT)) loadVideos();
});

document.addEventListener("click", (event) => {
  const { target } = event;
  if (target.closest("[data-video] button")) {
    localStorage.setItem(YOUTUBE_CONSENT, "yes");
    loadVideos();
  } else if (target.closest("[data-revoke-youtube]")) {
    localStorage.removeItem(YOUTUBE_CONSENT);
    alert("Die Einwilligung ist widerrufen.");
  } else if (target.closest("[data-print]")) {
    print();
  } else if (target.matches("[data-copy]")) {
    const field = target.parentElement.querySelector("[data-select]");
    field.select();
    navigator.clipboard?.writeText(field.value).then(() => {
      target.textContent = "Kopiert";
    });
  } else if (target.matches("[data-select]")) {
    target.select();
  }
});

document.addEventListener("change", ({ target }) => {
  const maxMb = Number(target.dataset.maxMb);
  if (maxMb && target.files[0]?.size > maxMb * 1e6) {
    alert(`Diese Datei ist zu groß. Möglich sind ${maxMb} MB.`);
    target.value = "";
  }
  if (target.matches("[data-check-all]")) {
    for (const box of target.form.querySelectorAll("[name=item]:enabled")) box.checked = target.checked;
  } else if (target.id === "assignment") {
    markIncluded(target);
  } else if (target.matches("[data-check-area]")) {
    for (const box of target.closest("fieldset").querySelectorAll("[name=topic]")) box.checked = target.checked;
  } else if (target.name === "topic") {
    showArea(target.closest("fieldset"));
  }
});

// Questions the chosen assignment already has cannot be ticked again.
function markIncluded(select) {
  const included = new Set((select.selectedOptions[0]?.dataset.items ?? "").split(" "));
  for (const box of select.form.querySelectorAll("[name=item]")) {
    const has = included.has(box.value);
    if (has || box.disabled) box.checked = false;
    box.disabled = has;
    box.closest("li").classList.toggle("is-included", has);
  }
}

// The box of an area is ticked when all of its topics are.
function showArea(fieldset) {
  const boxes = [...fieldset.querySelectorAll("[name=topic]")];
  const all = fieldset.querySelector("[data-check-area]");
  all.checked = boxes.every((box) => box.checked);
  all.indeterminate = !all.checked && boxes.some((box) => box.checked);
}

// Also after going back, when browsers restore what was chosen.
addEventListener("pageshow", () => {
  const select = document.querySelector("select#assignment");
  if (select) markIncluded(select);
  for (const box of document.querySelectorAll("[data-check-area]")) showArea(box.closest("fieldset"));
});

// Matura mode: answers are kept after every change, the clock hands in at the end.
const CLOCK_HIDDEN = "clock-hidden";
let saving = Promise.resolve();
document.addEventListener("change", ({ target }) => {
  const form = target.closest("form[data-autosave]");
  if (!form) return;
  const state = form.querySelector("[data-save-state]");
  const body = new URLSearchParams(new FormData(form));
  body.set("autosave", "1");
  // One after the other, so that an older state never wins.
  saving = saving
    .then(() => fetch(form.action, { method: "POST", body, keepalive: true }))
    .then((response) => {
      // Handed in elsewhere, or signed out.
      if (response.redirected) location.href = response.url;
      else state.textContent = response.ok ? "Gespeichert" : "Nicht gespeichert";
    })
    .catch(() => {
      state.textContent = "Nicht gespeichert, keine Verbindung";
    });
});

document.addEventListener("DOMContentLoaded", () => {
  const clock = document.querySelector("[data-seconds]");
  if (!clock) return;
  const end = Date.now() + Number(clock.dataset.seconds) * 1000;
  const time = clock.querySelector(".clock-time");
  const show = (hidden) => {
    clock.classList.toggle("is-hidden", hidden);
    clock.querySelector(".clock-action").textContent = hidden ? "Zeit einblenden" : "ausblenden";
  };
  show(localStorage.getItem(CLOCK_HIDDEN) !== null);
  clock.addEventListener("click", () => {
    const hide = !clock.classList.contains("is-hidden");
    if (hide) localStorage.setItem(CLOCK_HIDDEN, "yes");
    else localStorage.removeItem(CLOCK_HIDDEN);
    show(hide);
  });
  const tick = () => {
    const left = Math.max(0, Math.ceil((end - Date.now()) / 1000));
    const two = (n) => String(n).padStart(2, "0");
    time.textContent = `${Math.floor(left / 3600)}:${two(Math.floor(left / 60) % 60)}:${two(left % 60)}`;
    clock.classList.toggle("is-short", left < 600);
    if (left > 0) return;
    clearInterval(timer);
    const form = document.querySelector("form[data-autosave]");
    if (form) form.requestSubmit();
    else location.href = clock.dataset.end;
  };
  const timer = setInterval(tick, 1000);
  tick();
  clock.classList.add("is-ready");
});

document.addEventListener("submit", (event) => {
  const question = event.target.dataset.confirm;
  if (question && !confirm(question)) event.preventDefault();
});
