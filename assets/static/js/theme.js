// Light or dark: what was chosen in the header, otherwise like the device.
const THEME = "theme";
const deviceIsDark = matchMedia("(prefers-color-scheme: dark)");

const deviceTheme = () => (deviceIsDark.matches ? "dark" : "light");
const currentTheme = () => localStorage.getItem(THEME) || deviceTheme();

function applyTheme() {
  document.documentElement.dataset.bsTheme = currentTheme();
}

applyTheme();
deviceIsDark.addEventListener("change", applyTheme);
// Paper is always light.
addEventListener("beforeprint", () => {
  document.documentElement.dataset.bsTheme = "light";
});
addEventListener("afterprint", applyTheme);

document.addEventListener("DOMContentLoaded", () => {
  const button = document.querySelector("[data-theme-toggle]");
  if (!button) return;
  const showState = () => button.setAttribute("aria-pressed", currentTheme() === "dark");
  showState();
  button.hidden = false;
  deviceIsDark.addEventListener("change", showState);
  button.addEventListener("click", () => {
    const wanted = currentTheme() === "dark" ? "light" : "dark";
    // Back to what the device has: follow it again from now on.
    if (wanted === deviceTheme()) localStorage.removeItem(THEME);
    else localStorage.setItem(THEME, wanted);
    applyTheme();
    showState();
  });
});
