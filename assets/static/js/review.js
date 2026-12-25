// A reviewer has to see the descriptions of the figures too.
document.addEventListener("DOMContentLoaded", () => {
  for (const img of document.querySelectorAll(".exam-text img")) {
    const alt = document.createElement("div");
    alt.className = "alt-text";
    alt.textContent = "Bildbeschreibung: " + img.alt;
    img.after(alt);
  }
});
