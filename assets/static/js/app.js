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
  const { status } = event.detail.xhr;
  // Signed out in the meantime: reloading leads to the sign-in page and back.
  if (status === 401) location.reload();
  // The other one has called off the duel. Other errors may be gone in a second.
  else if (event.detail.elt.matches("[data-poll]")) {
    if (status === 404) location.href = "/duels";
  }
  else alert("Das hat leider nicht geklappt. Bitte versuche es noch einmal.");
});
document.addEventListener("htmx:sendError", (event) => {
  if (!event.detail.elt.matches("[data-poll]")) alert("Keine Verbindung. Bitte versuche es noch einmal.");
});

// Left over from when videos were embedded.
localStorage.removeItem("youtube-consent");

document.addEventListener("click", (event) => {
  const { target } = event;
  if (target.closest("[data-print]")) {
    print();
  } else if (target.matches("[data-copy]")) {
    const field = target.parentElement.querySelector("[data-select]");
    field.select();
    navigator.clipboard?.writeText(field.value).then(() => {
      target.textContent = "Kopiert";
    });
  } else if (target.matches("[data-select]")) {
    target.select();
  } else if (target.matches("[data-shuffle]")) {
    for (const part of target.form.querySelectorAll("fieldset")) {
      const choices = part.querySelectorAll("input");
      choices[Math.floor(Math.random() * choices.length)].checked = true;
    }
    target.form.dispatchEvent(new Event("change"));
  }
});

document.addEventListener("change", ({ target }) => {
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

// Duels: the time for a question, or until the next one. The server decides; at the
// end this only hands in what is there, or asks at once how it goes on.
function startCountdowns() {
  for (const el of document.querySelectorAll("[data-countdown]:not([data-until])")) {
    el.dataset.until = Date.now() + Number(el.dataset.countdown);
  }
  showShareButtons();
}

// Opens WhatsApp, iMessage and so on. Browsers without it, or without HTTPS, keep only the
// button to copy the link; on phones sharing is the main thing to do.
function showShareButtons() {
  if (!navigator.share) return;
  const phone = matchMedia("(pointer: coarse)").matches;
  for (const button of document.querySelectorAll("[data-share][hidden]")) {
    button.hidden = false;
    if (!phone) continue;
    button.classList.replace("btn-outline-primary", "btn-primary");
    button.parentElement.querySelector("[data-copy]").classList.replace("btn-primary", "btn-outline-primary");
  }
}
function showCountdowns() {
  for (const el of document.querySelectorAll("[data-until]")) {
    const left = Math.max(0, Number(el.dataset.until) - Date.now());
    const seconds = Math.ceil(left / 1000);
    const text = seconds < 60 ? String(seconds) : `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
    el.querySelector("[data-countdown-text]").textContent = text;
    const bar = el.querySelector("progress");
    if (bar) bar.value = left;
    el.classList.toggle("is-short", Boolean(bar) && seconds <= 10);
    // A moment later, so that it is over on the server as well.
    if (Date.now() < Number(el.dataset.until) + 100 || el.dataset.over) continue;
    el.dataset.over = "yes";
    const form = document.querySelector("form[data-duel-answer]");
    if (form) form.requestSubmit();
    else htmx.trigger("#duel-players", "news");
  }
}
document.addEventListener("DOMContentLoaded", () => {
  startCountdowns();
  if (!document.getElementById("duel")) return;
  showCountdowns();
  setInterval(showCountdowns, 200);
});
document.addEventListener("htmx:afterSettle", () => {
  startCountdowns();
  showCountdowns();
});
document.addEventListener("click", ({ target }) => {
  if (!target.matches("[data-share]")) return;
  // The link is part of the text: some apps drop the text when they get a separate `url`.
  navigator.share({ text: `${target.dataset.shareText}\n${target.dataset.share}` }).catch(() => {});
});

document.addEventListener("submit", (event) => {
  const question = event.target.dataset.confirm;
  if (question && !confirm(question)) event.preventDefault();
});

// Offers to install the site as an app. Chrome, Edge and so on say when that is possible
// and bring their own dialog; on iPhones and iPads, and in
// Firefox on Android, one has to do it by hand.
const INSTALL_DISMISSED = "install-dismissed";
let installPrompt;
function offerInstall(selector) {
  const offer = document.querySelector("[data-install]");
  if (!offer) return false;
  // The start page has only a small button, which cannot be dismissed.
  if (offer.querySelector("[data-install-dismiss]") && localStorage.getItem(INSTALL_DISMISSED) !== null) return false;
  for (const el of offer.querySelectorAll(selector)) el.hidden = false;
  offer.hidden = false;
  return true;
}
function hideInstall() {
  const offer = document.querySelector("[data-install]");
  if (offer) offer.hidden = true;
}
addEventListener("beforeinstallprompt", (event) => {
  if (!offerInstall("[data-install-prompt]")) return;
  // Instead of the browser's own banner.
  event.preventDefault();
  installPrompt = event;
});
addEventListener("appinstalled", hideInstall);
document.addEventListener("DOMContentLoaded", () => {
  // Only Apple has `standalone`; it is true when opened from the home screen.
  if (navigator.standalone === false && navigator.maxTouchPoints > 1) {
    offerInstall("[data-install-manual], [data-install-ios]");
  } else if (/Android.*Firefox\//.test(navigator.userAgent) && !matchMedia("(display-mode: standalone)").matches) {
    offerInstall("[data-install-manual], [data-install-firefox]");
  }
});
document.addEventListener("click", async ({ target }) => {
  if (target.matches("[data-install-dismiss]")) {
    localStorage.setItem(INSTALL_DISMISSED, "yes");
    hideInstall();
  } else if (target.matches("button[data-install-prompt]") && installPrompt) {
    // Works only once per event.
    const prompt = installPrompt;
    installPrompt = undefined;
    hideInstall();
    await prompt.prompt();
  }
});
