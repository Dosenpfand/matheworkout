// Light or dark: what was chosen in the footer, otherwise like the device.
const THEME = "theme";
const deviceIsDark = matchMedia("(prefers-color-scheme: dark)");

function applyTheme() {
  const chosen = localStorage.getItem(THEME);
  document.documentElement.dataset.bsTheme = chosen || (deviceIsDark.matches ? "dark" : "light");
}

applyTheme();
deviceIsDark.addEventListener("change", applyTheme);
// Paper is always light.
addEventListener("beforeprint", () => {
  document.documentElement.dataset.bsTheme = "light";
});
addEventListener("afterprint", applyTheme);

document.addEventListener("DOMContentLoaded", () => {
  const label = document.querySelector("[data-theme-choice]");
  if (!label) return;
  const select = label.querySelector("select");
  select.value = localStorage.getItem(THEME) ?? "";
  label.hidden = false;
  select.addEventListener("change", () => {
    if (select.value) localStorage.setItem(THEME, select.value);
    else localStorage.removeItem(THEME);
    applyTheme();
  });
});
