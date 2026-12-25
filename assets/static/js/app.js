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

document.addEventListener("DOMContentLoaded", () => renderMath(document));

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
