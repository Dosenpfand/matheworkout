// Formulas arrive as LaTeX in .math elements, on page load and in HTMX swaps.
function renderMath(root) {
  for (const el of root.querySelectorAll(".math:not([data-done])")) {
    katex.render(el.textContent, el, { throwOnError: false });
    el.dataset.done = "";
  }
}

document.addEventListener("DOMContentLoaded", () => renderMath(document));
document.addEventListener("htmx:afterSwap", (event) => renderMath(event.detail.target));
