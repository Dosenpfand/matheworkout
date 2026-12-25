// Reads a JSON list of [place, formula] and prints those KaTeX cannot parse.
const katex = require("../../assets/static/vendor/katex/katex.min.js");
let input = "";
process.stdin.on("data", (d) => (input += d));
process.stdin.on("end", () => {
  for (const [place, tex] of JSON.parse(input)) {
    try {
      katex.renderToString(tex, { throwOnError: true, strict: "error" });
    } catch (e) {
      console.log(`${place}: ${e.message}`);
    }
  }
});
